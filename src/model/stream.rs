//! OpenAI-compatible SSE subset. Only dispatch a tool after stop and [DONE].
use super::{Completion, Report, Result};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Frame {
    choices: Vec<Value>,
    usage: Option<Report>,
}

#[derive(Default)]
pub(super) struct Stream {
    line: Vec<u8>,
    event: String,
    content: String,
    finish: Option<String>,
    usage: Option<Report>,
}

impl Stream {
    // The caller bounds cumulative wire bytes, including comments and framing.
    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<bool> {
        for &byte in bytes {
            if byte != b'\n' {
                self.line.push(byte);
                continue;
            }
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            if self.line.is_empty() {
                if self.event.is_empty() {
                    continue;
                }
                if self.event.trim() == "[DONE]" {
                    return Ok(true);
                }
                let frame: Frame =
                    serde_json::from_str(&self.event).map_err(|_| "invalid stream event")?;
                self.event.clear();
                if frame.usage.is_some() && self.usage.is_some() {
                    // Stop at the duplicate. Later errors must not erase the observation.
                    self.usage = Some(Report::Invalid(serde::de::IgnoredAny));
                    return Ok(true);
                }
                self.apply(frame)?;
            } else if let Some(data) = self.line.strip_prefix(b"data:") {
                self.event
                    .push_str(std::str::from_utf8(data).map_err(|_| "invalid stream encoding")?);
                self.event.push('\n');
            }
            self.line.clear();
        }
        Ok(false)
    }

    fn apply(&mut self, frame: Frame) -> Result<()> {
        if frame.usage.is_some() {
            self.usage = frame.usage;
        }
        let choice = match frame.choices.as_slice() {
            [] => return Ok(()),
            [v] if v["index"] == 0 && self.finish.is_none() => v,
            _ => return Err("unexpected stream choice".into()),
        };
        match &choice["delta"]["content"] {
            Value::String(text) => self.content.push_str(text),
            Value::Null => {}
            _ => return Err("invalid stream content".into()),
        }
        if !choice["finish_reason"].is_null() {
            self.finish = Some(
                choice["finish_reason"]
                    .as_str()
                    .ok_or("invalid finish reason")?
                    .to_owned(),
            );
        }
        Ok(())
    }

    pub(super) fn finish(self, done: bool) -> Completion {
        // An absent finish reason becomes explicit null, rejected after accounting.
        Completion {
            choices: json!([{"message":{"content":self.content},"finish_reason":self.finish}]),
            usage: self.usage,
            truncated: !done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbitrary_packet_boundaries_preserve_unicode_and_multiline_frames() {
        let frames = concat!(
            ": keepalive\r\n\r\n",
            r#"data: {"choices":[{"index":0,"delta":{"content":"猫🐬"},"#,
            "\r\n",
            r#"data: "finish_reason":"stop"}]}"#,
            "\r\n\r\ndata: [DONE]\r\n\r\n"
        );
        for split in 0..frames.len() {
            let mut stream = Stream::default();
            let (a, b) = frames.as_bytes().split_at(split);
            assert!(!stream.push(a).unwrap());
            assert!(stream.push(b).unwrap());
            let result = stream.finish(true);
            assert_eq!(result.choices[0]["message"]["content"], "猫🐬");
            assert_eq!(result.choices[0]["finish_reason"], "stop");
        }
    }
}
