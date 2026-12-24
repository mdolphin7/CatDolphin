//! Loopback transport and wire decoding. No tool or ledger access.
mod stream;
use super::Result;
use reqwest::{Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::num::NonZeroU16;

const RESPONSE_LIMIT: usize = 64 * 1024;
pub(super) struct Provider {
    client: Client,
    endpoint: String,
}
pub(super) enum Observation {
    Reported {
        input: u32,
        output: u32,
        cached: u32,
    },
    Missing {
        output: Option<u32>,
    },
    Invalid,
}
impl Completion {
    // Inspect counters independently of the finish reason and action payload.
    pub(super) fn observation(&self) -> Observation {
        let counts = match &self.usage {
            None => return Observation::Missing { output: None },
            Some(Report::Invalid(_)) => return Observation::Invalid,
            Some(Report::Counts(counts)) => counts,
        };
        let cached = counts
            .prompt_tokens_details
            .as_ref()
            .and_then(|d| d.cached_tokens)
            .unwrap_or(0);
        match (counts.prompt_tokens, counts.completion_tokens) {
            (Some(input), _) if cached > input => Observation::Invalid,
            (Some(input), Some(output)) => Observation::Reported {
                input,
                output,
                cached,
            },
            (_, output) => Observation::Missing { output },
        }
    }
    pub(super) fn content(&self) -> Result<&str> {
        if self.truncated {
            return Err("stream ended before [DONE]".into());
        }
        let choice = self.choices.get(0).ok_or("missing model choice")?;
        // Some local servers omit this field. An explicit non-stop result
        // can still contain parseable JSON, but cannot authorize an action.
        if choice
            .get("finish_reason")
            .is_some_and(|reason| reason != "stop")
        {
            return Err("incomplete model choice".into());
        }
        let content = choice
            .pointer("/message/content")
            .and_then(Value::as_str)
            .ok_or("missing model content")?;
        if content.len() > 8192 {
            return Err("action too large".into());
        }
        Ok(content)
    }
}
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
pub(super) struct Completion {
    // Account for reported usage even if a provider returns no usable content.
    #[serde(default)]
    choices: Value,
    usage: Option<Report>,
    #[serde(skip)]
    truncated: bool,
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
#[derive(Deserialize)]
struct Details {
    cached_tokens: Option<u32>,
}

impl Provider {
    pub(super) fn new(port: NonZeroU16) -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .retry(reqwest::retry::never())
            .redirect(Policy::none())
            .build()?;
        let endpoint = format!("http://127.0.0.1:{}/v1/chat/completions", port);
        Ok(Self { client, endpoint })
    }
    pub(super) async fn complete(
        &self,
        model: &str,
        messages: &[Value],
        cap: u32,
        stream: bool,
    ) -> Result<Completion> {
        let body = Request {
            model,
            messages,
            max_tokens: cap,
            stream,
            stream_options: stream.then(|| json!({"include_usage":true})),
            response_format: json!({"type":"json_object"}),
        };
        let mut r = self.client.post(&self.endpoint).json(&body).send().await?;
        if !r.status().is_success() {
            return Err(format!("model returned HTTP {}", r.status().as_u16()).into());
        }
        let mut remaining = RESPONSE_LIMIT;
        let mut data = Vec::new();
        let mut stream = stream::Stream::default();
        while let Some(chunk) = r.chunk().await? {
            remaining = remaining
                .checked_sub(chunk.len())
                .ok_or("response too large")?;
            if body.stream {
                if stream.push(&chunk)? {
                    return Ok(stream.finish(true));
                }
            } else {
                data.extend_from_slice(&chunk);
            }
        }
        if body.stream {
            // Keep a decoded usage trailer on clean EOF, but never run a partial action.
            return Ok(stream.finish(false));
        }
        Ok(serde_json::from_slice(&data).map_err(|_| "invalid completion")?)
    }
}
