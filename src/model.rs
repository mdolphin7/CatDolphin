//! Shared loopback transport and accounting for bounded model calls.
mod stream;
use catdolphin::{Ledger, Usage};
use reqwest::{Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::num::NonZeroU16;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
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
pub(crate) struct Completion {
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
pub(crate) struct Model {
    client: Client,
    endpoint: String,
}
impl Model {
    pub(crate) fn new(port: NonZeroU16) -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .retry(reqwest::retry::never())
            .redirect(Policy::none())
            .build()?;
        let endpoint = format!("http://127.0.0.1:{}/v1/chat/completions", port);
        Ok(Self { client, endpoint })
    }
    pub(crate) async fn request(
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
impl Completion {
    pub(crate) fn checked(
        self,
        ledger: &mut Ledger,
        id: i64,
        step: u32,
        model: &str,
        cap: u32,
    ) -> Result<(String, u32, bool)> {
        let mut missing = false;
        let counts = match self.usage {
            None => None,
            Some(Report::Counts(counts)) if !counts.inconsistent() => Some(counts),
            _ => {
                ledger.record_invalid(id, step.to_string(), model.to_owned())?;
                return Err("invalid provider usage".into());
            }
        };
        let spent = counts
            .as_ref()
            .and_then(|u| u.completion_tokens)
            .unwrap_or(cap);
        if let Some(Counts {
            prompt_tokens: Some(input),
            completion_tokens: Some(output),
            prompt_tokens_details,
        }) = counts
        {
            ledger.record(
                id,
                Usage {
                    call_id: step.to_string(),
                    model: model.to_owned(),
                    input,
                    output,
                    cached: prompt_tokens_details
                        .and_then(|d| d.cached_tokens)
                        .unwrap_or(0),
                    cost_microusd: None,
                },
            )?;
        } else if ledger.record_missing(id, step.to_string(), model.to_owned())? {
            missing = true;
        }
        // Preserve reported usage even when a provider exceeds the requested cap.
        if spent > cap {
            return Err("model exceeded requested output tokens".into());
        }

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
        Ok((content.to_owned(), spent, missing))
    }
}
