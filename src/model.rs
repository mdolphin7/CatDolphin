//! Shared loopback transport and accounting for bounded model calls.
mod stream;
use crate::CliResult as Result;
use catdolphin::{Event, Ledger, Usage};
use reqwest::{Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::num::NonZeroU16;
const RESPONSE_LIMIT: usize = 64 * 1024;
#[derive(Serialize)]
struct Request<'a> {
    model: &'a str,
    messages: &'a [Value],
    max_tokens: u32,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<Value>,
    response_format: Value,
}
#[derive(Deserialize)]
struct Completion {
    // Account for reported usage even if a provider returns no usable content.
    #[serde(default)]
    choices: Value,
    usage: Option<Report>,
    #[serde(skip)]
    stream_error: Option<Box<dyn std::error::Error>>,
}
// Decode directly so duplicate counters fail before an object map can overwrite them.
#[derive(Deserialize)]
#[serde(untagged)]
enum Report {
    Counts(Counts),
    Invalid(serde::de::IgnoredAny),
}
#[derive(Deserialize)]
struct Counts {
    prompt_tokens: Option<u32>,
    completion_tokens: Option<u32>,
    prompt_tokens_details: Option<Details>,
}
impl Counts {
    fn inconsistent(&self) -> bool {
        let cached = self
            .prompt_tokens_details
            .as_ref()
            .and_then(|d| d.cached_tokens);
        matches!((cached,self.prompt_tokens), (Some(c),Some(i)) if c>i)
    }
}
#[derive(Deserialize)]
struct Details {
    cached_tokens: Option<u32>,
}
pub(crate) fn valid_name(name: &str) -> bool {
    name.len() <= 256 && !name.trim().is_empty() && !name.chars().any(char::is_control)
}

struct Model {
    client: Client,
    endpoint: String,
}
impl Model {
    fn new(port: NonZeroU16) -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .retry(reqwest::retry::never())
            .redirect(Policy::none())
            .build()?;
        let endpoint = format!("http://127.0.0.1:{}/v1/chat/completions", port);
        Ok(Self { client, endpoint })
    }
    async fn request(
        &self,
        model: &str,
        messages: &[Value],
        cap: u32,
        stream: bool,
        step: u32,
        pending: &mut Pending,
    ) -> Result<Completion> {
        let body = Request {
            model,
            messages,
            max_tokens: cap,
            stream,
            stream_options: stream.then(|| json!({"include_usage":true})),
            response_format: json!({"type":"json_object"}),
        };
        let request = self.client.post(&self.endpoint).json(&body).build()?;
        pending.step = Some(step);
        let mut r = self.client.execute(request).await?;
        if !r.status().is_success() {
            return Err(format!("model returned HTTP {}", r.status().as_u16()).into());
        }
        let mut remaining = RESPONSE_LIMIT;
        let mut data = Vec::new();
        let events = &mut pending.events;
        while let Some(chunk) = r.chunk().await? {
            remaining = remaining
                .checked_sub(chunk.len())
                .ok_or("response too large")?;
            if stream {
                match events.push(&chunk) {
                    Ok(false) => continue,
                    result => return std::mem::take(events).finish(result),
                }
            }
            data.extend_from_slice(&chunk);
        }
        if stream {
            return std::mem::take(events).finish(Ok(false));
        }
        Ok(serde_json::from_slice(&data).map_err(|_| "invalid completion")?)
    }
}
// The caller owns this state outside the cancellable request future.
#[derive(Default)]
pub(crate) struct Pending {
    step: Option<u32>,
    events: stream::Stream,
}

impl Pending {
    pub fn settle(&mut self, ledger: &mut Ledger, id: i64, model: &str) -> Result<()> {
        if let Some(step) = self.step.take() {
            record(ledger, id, step, model, self.events.usage.take())?;
        }
        Ok(())
    }
}

enum Observation {
    Measured(u32),
    Missing(Option<u32>),
    Invalid,
}

fn record(
    ledger: &mut Ledger,
    id: i64,
    step: u32,
    model: &str,
    usage: Option<Report>,
) -> Result<Observation> {
    let call_id = step.to_string();
    let model = model.to_owned();
    let (counts, invalid) = match usage {
        Some(Report::Counts(c)) if !c.inconsistent() => (Some(c), false),
        None => (None, false),
        Some(_) => (None, true),
    };
    let spent = counts.as_ref().and_then(|c| c.completion_tokens);
    let (event, observation) = if let Some(Counts {
        prompt_tokens: Some(input),
        completion_tokens: Some(output),
        prompt_tokens_details,
    }) = counts
    {
        (
            Event::Usage(Usage {
                call_id,
                model,
                input,
                output,
                cached: prompt_tokens_details
                    .and_then(|d| d.cached_tokens)
                    .unwrap_or(0),
                cost_microusd: None,
            }),
            Observation::Measured(output),
        )
    } else {
        let observation = if invalid {
            Observation::Invalid
        } else {
            Observation::Missing(spent)
        };
        (
            Event::UsageMissing {
                call_id,
                model,
                invalid,
            },
            observation,
        )
    };
    if let Some(pending) = ledger.record_or_defer(id, event)? {
        return Err(pending.into());
    }
    Ok(observation)
}

// Only fixed host diagnostics may be displayed for a rejected model turn.
#[derive(Debug, thiserror::Error)]
#[error("{reason}")]
pub(crate) struct TurnFailure {
    pub id: i64,
    pub reason: &'static str,
}

impl Completion {
    fn checked(
        self,
        ledger: &mut Ledger,
        id: i64,
        step: u32,
        model: &str,
        cap: u32,
    ) -> Result<(String, u32, bool)> {
        let (spent, missing) = match record(ledger, id, step, model, self.usage)? {
            Observation::Measured(n) => (n, false),
            Observation::Missing(n) => (n.unwrap_or(cap), true),
            Observation::Invalid => return Err("invalid provider usage".into()),
        };
        // Preserve reported usage even when a provider exceeds the requested cap.
        if spent > cap {
            return Err("model exceeded requested output tokens".into());
        }

        if let Some(error) = self.stream_error {
            return Err(error);
        }
        let choice = self.choices.get(0).ok_or("missing model choice")?;
        // Some local servers omit this field. An explicit non-stop result
        // can still contain parseable JSON, but cannot authorize an action.
        if choice
            .get("finish_reason")
            .is_some_and(|reason| reason != "stop")
        {
            return Err(TurnFailure {
                id,
                reason: "incomplete model choice",
            }
            .into());
        }
        let content = choice
            .pointer("/message/content")
            .and_then(Value::as_str)
            .ok_or("missing model content")?;
        if content.len() > 8192 {
            return Err("action too large".into());
        }
        Ok((content.to_owned(), spent, missing))
    }
}

/// A single run's model turns. The caller owns cancellation and tool permissions.
pub(crate) struct Session<'a> {
    provider: Model,
    name: &'a str,
    run: i64,
    steps: std::ops::RangeInclusive<u32>,
    request_cap: u32,
    remaining: u32,
    missing: u32,
}

impl<'a> Session<'a> {
    pub fn new(
        port: NonZeroU16,
        name: &'a str,
        run: i64,
        calls: u32,
        request_cap: u32,
        total: Option<u32>,
    ) -> Result<Self> {
        Ok(Self {
            provider: Model::new(port)?,
            name,
            run,
            steps: 1..=calls,
            request_cap,
            remaining: total.unwrap_or_else(|| calls.saturating_mul(request_cap)),
            missing: 0,
        })
    }

    pub fn has_steps(&self) -> bool {
        !self.steps.is_empty()
    }
    pub fn has_tokens(&self) -> bool {
        self.remaining > 0
    }
    pub fn unreported_calls(&self) -> u32 {
        self.missing
    }

    pub async fn next(
        &mut self,
        ledger: &mut Ledger,
        messages: &[Value],
        stream: bool,
        pending: &mut Pending,
    ) -> Result<(u32, String)> {
        let step = self.steps.next().ok_or("step budget exhausted")?;
        let cap = self.remaining.min(self.request_cap);
        if cap == 0 {
            return Err("output token budget exhausted".into());
        }
        // Reserve before dispatch. A failed or interrupted call cannot refund itself.
        self.remaining -= cap;
        let response = self
            .provider
            .request(self.name, messages, cap, stream, step, pending)
            .await?;
        // From here through accounting there are no suspension points.
        pending.step = None;
        let (text, spent, missing) = response.checked(ledger, self.run, step, self.name, cap)?;
        self.remaining += cap - spent;
        self.missing += u32::from(missing);
        Ok((step, text))
    }
}
