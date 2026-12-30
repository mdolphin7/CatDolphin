mod ask;
mod dashboard;
mod dispatch;
mod model;
mod output;
mod process;
mod repair;
use catdolphin::{Ledger, MemoryKey, Outcome, Status, Usage};
use clap::{CommandFactory, Parser, Subcommand};
use std::{path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(version, about = "Ask a local model about a file and track agent runs")]
struct Cli {
    /// SQLite file (defaults to the user's local data directory).
    #[arg(long, global = true, env = "CATD_DB", hide_env_values = true)]
    db: Option<PathBuf>,
    /// Emit machine-readable JSON on stdout.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}
#[derive(Clone, clap::ValueEnum)]
enum MemoryAction {
    Put,
    Get,
    Forget,
}

#[derive(Clone, clap::ValueEnum)]
enum SkillAction {
    Learn,
    /// Score a candidate format on synthetic cases without saving it.
    Evaluate,
    /// Recheck a trial and explicitly enable its eligible fallback format.
    Promote,
    /// Restore the previous distinct format once, without reading stdin.
    Rollback,
    Run,
    Forget,
}

#[derive(Subcommand)]
enum QueueAction {
    /// Register a synthetic event. Due time is Unix seconds.
    Add {
        event: String,
        label: String,
        #[arg(long)]
        due: i64,
    },
    /// Inspect the latest state of one event.
    Get { event: String },
    /// List terminal escalations after a queue sequence, without acting on them.
    Reviews {
        #[arg(long, default_value_t = 0)]
        after: i64,
        #[arg(long, default_value_t = 100)]
        limit: u32,
    },
    /// Claim or escalate one due job at the supplied Unix time.
    Tick {
        #[arg(long)]
        now: i64,
    },
    /// Acknowledge one unexpired attempt at the supplied Unix time.
    Complete {
        event: String,
        #[arg(long)]
        attempt: i64,
        #[arg(long)]
        now: i64,
    },
    /// Bind an active lease to a simulated worker. Read synthetic text from stdin.
    Assign {
        event: String,
        #[arg(long)]
        attempt: i64,
        #[arg(long)]
        now: i64,
        #[arg(long)]
        worker: String,
        /// Run and verify one fixed local worker over stdin/stdout.
        #[arg(long)]
        local: bool,
    },
    /// Dispatch two leased synthetic jobs to local workers. Read a JSON pair from stdin.
    Dispatch {
        #[arg(long)]
        now: i64,
    },
    /// Verify a JSON source and worker reply from stdin.
    Verify {
        event: String,
        #[arg(long)]
        now: i64,
    },
    /// Cancel a pending or running event. Repeated cancellation has no effect.
    Cancel { event: String },
}

#[derive(Subcommand)]
enum Command {
    /// Read one synthetic numeric lookup from stdin without opening a ledger.
    Worker,
    /// Ask about selected files or a trusted Git snapshot with checked citations.
    Ask(ask::Ask),
    /// Ask independent questions about explicit files or a pinned Git checkout.
    Chat(ask::Chat),
    /// List task names and symbols from a reviewed plan on stdin. JSON only, no execution.
    ListTasks {
        #[arg(long)]
        repo: PathBuf,
        /// Find one named task's approved definition and public test at the plan commit.
        #[arg(long, value_name = "NAME")]
        locate: Option<String>,
    },
    /// Preview repository evidence at HEAD. JSON only, no model or ledger.
    Locate {
        /// Literal search term, or a question with --infer-focus.
        literal: String,
        #[command(flatten)]
        lookup: ask::LookupOptions,
        /// Compare decimal literals in input order. Defaults to getters. Use =constants for policy modules.
        #[arg(long, value_enum, num_args = 0..=1, require_equals = true, default_missing_value = "getters",
              requires = "also_focus", conflicts_with_all = ["callers", "infer_focus"])]
        compare_integers: Option<ask::IntegerMode>,
        #[arg(long)]
        repo: PathBuf,
    },
    /// Check up to eight explicit integer rules at a reviewed commit. No model or ledger.
    CheckConstants {
        #[arg(long)]
        repo: PathBuf,
        /// Full reviewed commit ID.
        #[arg(long)]
        lookup_head: String,
        /// Compare rule outcomes with this full reviewed baseline commit ID.
        #[arg(long)]
        since: Option<String>,
        /// Insert a reviewed commit between --since and HEAD. Repeat at most twice, in order.
        #[arg(long, requires = "since")]
        checkpoint: Vec<String>,
        /// Repeat with LEFT:lt:RIGHT, LEFT:le:RIGHT or LEFT:eq:RIGHT.
        #[arg(long, required = true)]
        rule: Vec<ask::Rule>,
    },
    /// Inspect source changes from a full commit ID to pinned HEAD. Read-only JSON.
    Changes {
        #[arg(long)]
        repo: PathBuf,
        #[arg(long)]
        base: String,
    },
    /// Learn a setting from three explicit JSON source strings using a loopback model.
    Teach(ask::Teach),
    /// Reproduce a failing Python test at HEAD and emit a verified patch.
    Repair(repair::Repair),
    /// Inspect recent opted-in repair batches for one project, or clear their references.
    Experience {
        #[arg(long)]
        repo: PathBuf,
        #[arg(long)]
        clear: bool,
        /// Replay lower per-task attempt limits using existing ledger events.
        #[arg(long, conflicts_with = "clear")]
        retry_limits: bool,
        /// Include a summary for each recorded batch, newest completed first.
        #[arg(long, conflicts_with = "clear")]
        by_batch: bool,
    },
    /// Put a note from stdin, get its value or forget it in one project.
    Memory {
        action: MemoryAction,
        key: String,
        #[arg(long)]
        project: PathBuf,
    },
    /// Learn from three approved examples or run a numeric lookup on stdin.
    Skill {
        action: SkillAction,
        /// Evaluation ID from skill evaluate. Required only for promote.
        #[arg(long)]
        evaluation: Option<String>,
        field: String,
        #[arg(long)]
        project: PathBuf,
    },
    /// Route a JSON array of up to eight synthetic progress events to local drafts.
    Batch {
        #[arg(long)]
        project: PathBuf,
        /// Emit individual JSON receipts with this many milliseconds between events.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=5000))]
        stream_ms: Option<u64>,
    },
    /// Prepare a local draft from a JSON array of synthetic progress percentages on stdin.
    Draft {
        #[arg(long)]
        project: PathBuf,
        workflow: catdolphin::delegation::Workflow,
        request: String,
    },
    /// Inspect one recorded draft decision without regenerating text.
    Decision {
        #[arg(long)]
        project: PathBuf,
        request: String,
    },
    /// Inspect or set the observation limit for a local draft. Zero disables it.
    Policy {
        #[arg(long)]
        project: PathBuf,
        workflow: catdolphin::delegation::Workflow,
        #[arg(long)]
        limit: Option<u8>,
    },
    /// Manage synthetic local events without executing their labels.
    Queue {
        #[arg(long)]
        project: PathBuf,
        #[command(subcommand)]
        action: QueueAction,
    },
    /// Register a run. This does not execute a prompt.
    Start {
        label: String,
        #[arg(long)]
        parent: Option<i64>,
    },
    /// Record one model call. Reuse the same call ID for retries.
    Record {
        run: i64,
        #[arg(long)]
        call_id: String,
        #[arg(long)]
        model: String,
        /// Total input tokens, including cached tokens.
        #[arg(long)]
        input: u32,
        #[arg(long)]
        output: u32,
        #[arg(long, default_value_t = 0)]
        cached: u32,
        /// Cost in millionths of USD. Omit when unknown.
        #[arg(long)]
        cost_microusd: Option<u64>,
    },
    /// End a run after its children finish.
    Finish { run: i64, outcome: Outcome },
    /// Show ledger-wide runs and this project's review queue once per second.
    Dashboard {
        #[arg(long)]
        project: PathBuf,
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=60))]
        frames: u8,
    },
    /// List all runs and lifetime usage for this ledger.
    Status {
        /// Include events up to and including this sequence number.
        #[arg(long)]
        at: Option<i64>,
    },
    /// Read the next page of the event log.
    Events {
        #[arg(long, default_value_t = 0)]
        after: i64,
        #[arg(long, default_value_t = 100)]
        limit: u32,
    },
}
fn display(s: &Status) {
    println!(
        "{} active ({} children) · {} runs without usage",
        s.active, s.active_children, s.runs_without_usage
    );
    for run in &s.runs {
        let mut usage = if run.usage.calls == 0 {
            "unknown".into()
        } else {
            format!("{} in / {} out", run.usage.input, run.usage.output)
        };
        if run.usage.unreported_calls > 0 {
            usage.push_str(&format!(" · {} missing usage", run.usage.unreported_calls));
        }
        let parent = run.parent.map(|p| format!(" ← #{p}")).unwrap_or_default();
        println!(
            "#{}{}  {:<10}  {}  [{}]",
            run.id, parent, run.state, run.label, usage
        );
    }
    let t = &s.totals;
    if t.unreported_calls > 0 {
        println!(
            "Usage unavailable for {} additional response(s)",
            t.unreported_calls
        );
    }
    if t.invalid_calls > 0 {
        println!("Invalid usage reports among these: {}", t.invalid_calls);
    }
    if t.calls > 0 {
        println!(
            "Reported: {} calls · {} input ({} cached) · {} output",
            t.calls, t.input, t.cached, t.output
        );
        let cost = t.known_cost_microusd;
        println!(
            "Priced subtotal: ${}.{:06} USD · {} unpriced calls",
            cost / 1_000_000,
            cost % 1_000_000,
            t.unpriced_calls
        );
    }
}

type CliResult<T> = Result<T, Box<dyn std::error::Error>>;

fn finish_run<T>(
    ledger: &mut Ledger,
    id: i64,
    result: CliResult<Option<T>>,
) -> CliResult<Option<T>> {
    let outcome = match &result {
        Ok(Some(_)) => Outcome::Succeeded,
        Ok(None) => Outcome::Cancelled,
        Err(_) => Outcome::Failed,
    };
    ledger.finish(id, outcome)?;
    result
}

fn publish_json(value: &impl serde::Serialize) -> CliResult<()> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    output::publish(bytes, ())?;
    Ok(())
}

fn bounded_input(limit: u64) -> CliResult<String> {
    read_input(limit, "input too large")
}

fn read_input(limit: u64, too_large: &'static str) -> CliResult<String> {
    use std::io::Read;
    let mut text = String::new();
    std::io::stdin().take(limit + 1).read_to_string(&mut text)?;
    if text.len() as u64 > limit {
        return Err(too_large.into());
    }
    Ok(text)
}

impl Command {
    fn sources(&self) -> &[PathBuf] {
        match self {
            Self::Ask(ask) => ask.sources(),
            Self::Chat(chat) => chat.sources(),
            _ => &[],
        }
    }
}

fn run(cli: Cli) -> CliResult<()> {
    if let Command::CheckConstants {
        repo,
        lookup_head,
        since,
        checkpoint,
        rule,
    } = &cli.command
    {
        return ask::check_constants(repo, lookup_head, since.as_deref(), checkpoint, rule);
    }
    if let Command::Changes { repo, base } = &cli.command {
        return ask::changes(repo, base);
    }
    if let Command::ListTasks { repo, locate } = &cli.command {
        return repair::list_tasks(repo, locate.as_deref());
    }
    if let Command::Locate {
        repo,
        literal,
        lookup,
        compare_integers,
    } = &cli.command
    {
        return ask::locate(repo, literal, lookup, *compare_integers);
    }
    if matches!(cli.command, Command::Worker) {
        return dispatch::worker();
    }
    match &cli.command {
        Command::Ask(ask) => ask.check_outputs()?,
        Command::Chat(chat) => chat.check_outputs()?,
        _ => (),
    }
    let path = match cli.db {
        Some(path) => path,
        None => dirs::data_local_dir()
            .ok_or("no data directory, use --db")?
            .join("catdolphin/ledger.sqlite3"),
    };
    if let Command::Experience {
        repo,
        by_batch: true,
        retry_limits,
        clear: false,
    } = &cli.command
    {
        let history = catdolphin::RepairHistory::new(repo)?;
        let ledger = Ledger::open_read_only(&path)?;
        return publish_json(&history.by_batch(&ledger, *retry_limits)?);
    }
    Ledger::validate_path(&path)?;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(dir)?;
    }
    for source in cli.command.sources() {
        ask::check_ledger(source, &path)?;
    }
    let mut ledger = Ledger::open(path)?;
    let result = match cli.command {
        Command::Worker
        | Command::ListTasks { .. }
        | Command::Locate { .. }
        | Command::Changes { .. }
        | Command::CheckConstants { .. } => {
            unreachable!("handled before ledger setup")
        }
        Command::Teach(teach) => {
            let receipt = teach.execute(&mut ledger)?;
            output::publish(format!("{receipt}\n").into_bytes(), ())?;
            return Ok(());
        }
        Command::Repair(repair) => return repair.execute(&mut ledger, cli.json),
        Command::Experience {
            repo,
            clear,
            retry_limits,
            ..
        } => {
            let history = catdolphin::RepairHistory::new(&repo)?;
            if clear {
                serde_json::json!({"deleted":history.clear(&mut ledger)?})
            } else if retry_limits {
                serde_json::to_value(history.retry_limits(&ledger)?)?
            } else {
                serde_json::to_value(history.summary(&ledger)?)?
            }
        }
        Command::Chat(chat) => return chat.execute(&mut ledger, cli.json),
        Command::Ask(ask) => return ask.execute(&mut ledger, cli.json),
        Command::Memory {
            action,
            key,
            project,
        } => {
            let key = MemoryKey::new(&project, &key)?;
            match action {
                MemoryAction::Put => {
                    use std::io::Read;
                    let mut input = String::new();
                    std::io::stdin().take(259).read_to_string(&mut input)?;
                    let note = input
                        .strip_suffix("\r\n")
                        .or_else(|| input.strip_suffix('\n'))
                        .unwrap_or(&input);
                    ledger.remember(&key, note)?;
                    serde_json::json!({"stored":true})
                }
                MemoryAction::Get => {
                    let note = ledger.recall(&key)?.ok_or("memory not found")?;
                    if !cli.json {
                        output::publish(format!("{note}\n").into_bytes(), ())?;
                        return Ok(());
                    }
                    serde_json::json!({"note":note})
                }
                MemoryAction::Forget => serde_json::json!({"deleted":ledger.forget(&key)?}),
            }
        }
        Command::Skill {
            action,
            evaluation,
            field,
            project,
        } => {
            if evaluation.is_some() != matches!(action, SkillAction::Promote) {
                return Err(
                    "skill promote requires --evaluation and other actions forbid it".into(),
                );
            }
            let skill = catdolphin::skill::SettingSkill::new(&project, &field)?;
            match action {
                SkillAction::Evaluate | SkillAction::Promote => {
                    let trial = serde_json::from_str(&bounded_input(256 * 1024)?)
                        .map_err(|_| "expected a JSON skill trial")?;
                    if let Some(id) = evaluation {
                        skill.promote(&mut ledger, &trial, &id)?;
                        serde_json::json!({"promoted":true})
                    } else {
                        serde_json::to_value(skill.evaluate(&ledger, &trial)?)?
                    }
                }
                SkillAction::Learn => {
                    let examples = serde_json::from_str(&bounded_input(256 * 1024)?)
                        .map_err(|_| "expected three JSON examples")?;
                    skill.learn(&mut ledger, &examples)?;
                    serde_json::json!({"learned":true})
                }
                SkillAction::Run => {
                    serde_json::json!({"hit":skill.apply(&ledger,&bounded_input(64 * 1024)?)?})
                }
                SkillAction::Rollback => {
                    skill.rollback(&mut ledger)?;
                    serde_json::json!({"restored":true})
                }
                SkillAction::Forget => serde_json::json!({"deleted":skill.forget(&mut ledger)?}),
            }
        }
        Command::Batch { project, stream_ms } => {
            let input = bounded_input(8192)?;
            if let Some(ms) = stream_ms {
                let mut steps = ledger.batch_steps(&project, &input)?;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                let interrupt = tokio::signal::ctrl_c();
                tokio::pin!(interrupt);
                // Advancing the iterator commits work, so wait before calling next().
                for i in 0..steps.len() {
                    let delay = std::time::Duration::from_millis(if i == 0 { 0 } else { ms });
                    let signal = runtime.block_on(async {
                        tokio::select! {
                            biased;
                            sig = &mut interrupt => Some(sig),
                            _ = tokio::time::sleep(delay) => None,
                        }
                    });
                    if let Some(result) = signal {
                        result?;
                        return Err("batch interrupted".into());
                    }
                    if let Some(step) = steps.next() {
                        publish_json(&step?)?;
                    }
                }
            } else {
                publish_json(&ledger.batch(&project, &input)?)?;
            }
            return Ok(());
        }
        Command::Draft {
            project,
            workflow,
            request,
        } => {
            let values: Vec<u8> = serde_json::from_str(&bounded_input(1024)?)
                .map_err(|_| "expected a JSON array of integer percentages")?;
            let draft = ledger.draft(&project, workflow, &request, &values)?;
            return publish_json(&draft);
        }
        Command::Decision { project, request } => serde_json::to_value(
            ledger
                .decision(&project, &request)?
                .ok_or("decision not found")?,
        )?,
        Command::Policy {
            project,
            workflow,
            limit,
        } => serde_json::to_value(match limit {
            Some(n) => ledger.set_policy(&project, workflow, n)?,
            None => ledger.policy(&project, workflow)?,
        })?,
        Command::Queue { project, action } => {
            let receipt = match action {
                QueueAction::Add { event, label, due } => {
                    serde_json::to_value(ledger.enqueue(&project, &event, &label, due)?)?
                }
                QueueAction::Get { event } => {
                    serde_json::to_value(ledger.job(&project, &event)?.ok_or("job not found")?)?
                }
                QueueAction::Reviews { after, limit } => {
                    serde_json::to_value(ledger.reviews(&project, after, limit)?)?
                }
                QueueAction::Tick { now } => serde_json::to_value(ledger.tick(&project, now)?)?,
                QueueAction::Complete {
                    event,
                    attempt,
                    now,
                } => {
                    serde_json::json!({"completed":ledger.complete_job(&project, &event, attempt, now)?})
                }
                QueueAction::Assign {
                    event,
                    attempt,
                    now,
                    worker,
                    local,
                } => {
                    let source = bounded_input(65536)?;
                    let project = project.canonicalize()?;
                    let job =
                        ledger.assign_job(&project, &event, attempt, now, &worker, &source)?;
                    if local {
                        let reply = dispatch::lookup(&job, &worker, &source)?;
                        if !ledger.verify_job(&project, &event, now, &source, &reply)? {
                            return Err("local reply rejected".into());
                        }
                        serde_json::json!({"accepted":true,"reply":reply})
                    } else {
                        serde_json::to_value(job)?
                    }
                }
                QueueAction::Dispatch { now } => {
                    let input = bounded_input(1024 * 1024)?;
                    dispatch::pair(&mut ledger, &project, now, &input)?
                }
                QueueAction::Verify { event, now } => {
                    #[derive(serde::Deserialize)]
                    #[serde(deny_unknown_fields)]
                    struct Envelope {
                        source: String,
                        reply: catdolphin::worker::Reply,
                    }
                    let envelope: Envelope = serde_json::from_str(&bounded_input(512 * 1024)?)
                        .map_err(|_| "invalid worker envelope")?;
                    let accepted = ledger.verify_job(
                        &project,
                        &event,
                        now,
                        &envelope.source,
                        &envelope.reply,
                    )?;
                    serde_json::json!({"accepted":accepted})
                }
                QueueAction::Cancel { event } => {
                    serde_json::json!({"cancelled":ledger.cancel_job(&project,&event)?})
                }
            };
            output::publish(format!("{receipt}\n").into_bytes(), ())?;
            return Ok(());
        }
        Command::Start { label, parent } => {
            let id = ledger.start(&label, parent)?;
            if !cli.json {
                println!("Started run #{id}");
                return Ok(());
            }
            serde_json::json!({"id":id})
        }
        Command::Record {
            run,
            call_id,
            model,
            input,
            output,
            cached,
            cost_microusd,
        } => {
            let recorded = ledger.record(
                run,
                Usage {
                    call_id,
                    model,
                    input,
                    output,
                    cached,
                    cost_microusd,
                },
            )?;
            if !cli.json {
                println!(
                    "{}",
                    if recorded {
                        "Usage recorded"
                    } else {
                        "Already recorded"
                    }
                );
                return Ok(());
            }
            serde_json::json!({"recorded":recorded})
        }
        Command::Finish { run, outcome } => {
            ledger.finish(run, outcome)?;
            if !cli.json {
                println!("Finished run #{run}");
                return Ok(());
            }
            serde_json::json!({"id":run,"outcome":outcome})
        }
        Command::Dashboard { project, frames } => {
            return dashboard::show(&ledger, &project, frames, cli.json);
        }
        Command::Status { at } => {
            let s = match at {
                Some(seq) => ledger.status_at(seq)?,
                None => ledger.status()?,
            };
            if !cli.json {
                display(&s);
                return Ok(());
            }
            serde_json::to_value(s)?
        }
        Command::Events { after, limit } => {
            let events = ledger.events(after, limit)?;
            if !cli.json {
                for e in events {
                    println!("{} {} #{} {:?}", e.seq, e.at, e.run_id, e.event);
                }
                return Ok(());
            }
            serde_json::to_value(events)?
        }
    };
    println!("{result}");
    Ok(())
}
// Only recover the subcommand for diagnostics. Never execute a partial parse.
fn known_non_file_command() -> bool {
    Cli::command()
        .ignore_errors(true)
        .try_get_matches()
        .is_ok_and(|matches| {
            matches
                .subcommand_name()
                .is_some_and(|name| !matches!(name, "ask" | "chat"))
        })
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => {
            if !err.use_stderr() {
                if !ask::help_allowed()
                    || output::publish(err.to_string().into_bytes(), ()).is_err()
                {
                    return ExitCode::FAILURE;
                }
            } else if ask::diagnostics_allowed(None) || known_non_file_command() {
                output::warn(err.to_string());
            }
            return ExitCode::from(err.exit_code() as u8);
        }
    };
    let sources = cli.command.sources().to_vec();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) if err.is::<ask::SourceOnStderr>() => ExitCode::FAILURE,
        Err(err) => {
            if sources
                .iter()
                .all(|path| ask::diagnostics_allowed(Some(path)))
            {
                output::warn(format!("catd: {err}\n"));
            }
            ExitCode::FAILURE
        }
    }
}
