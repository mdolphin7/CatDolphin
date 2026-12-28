use super::{Draft, Error, Ledger, Path, Result, Workflow, project_path, validate_values};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

fn route<'de, D: serde::Deserializer<'de>>(input: D) -> std::result::Result<Workflow, D::Error> {
    match String::deserialize(input)?.as_str() {
        "progress_summary" => Ok(Workflow::Report),
        "progress_question" => Ok(Workflow::Reply),
        _ => Err(serde::de::Error::custom("unknown progress event")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    id: String,
    #[serde(deserialize_with = "route")]
    kind: Workflow,
    values: Vec<u8>,
}

#[derive(Serialize)]
pub struct Receipt {
    pub id: String,
    #[serde(flatten)]
    pub result: BatchResult,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum BatchResult {
    Drafted(Draft),
    Denied { run_id: i64 },
    Conflict,
    PolicyChanged,
}

fn parse(input: &str) -> Result<Vec<Event>> {
    if input.len() > 8192 {
        return Err(Error::Invalid("batch exceeds 8 KiB"));
    }
    let items: Vec<&serde_json::value::RawValue> =
        serde_json::from_str(input).map_err(|_| Error::Invalid("expected a JSON event array"))?;
    if !(1..=8).contains(&items.len()) {
        return Err(Error::Invalid("expected 1–8 events"));
    }
    let mut seen = HashSet::new();
    let mut events = Vec::with_capacity(items.len());
    for item in items {
        // Serde also accepts positional arrays for structs. Require named fields
        // and decode directly so duplicate keys cannot be silently overwritten.
        if !item.get().starts_with('{') {
            return Err(Error::Invalid("expected an event object"));
        }
        let event: Event = serde_json::from_str(item.get())
            .map_err(|_| Error::Invalid("invalid progress event"))?;
        if !(1..=48).contains(&event.id.len())
            || !event
                .id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
            || !seen.insert(event.id.clone())
        {
            return Err(Error::Invalid("invalid or duplicate event ID"));
        }
        validate_values(&event.values)?;
        events.push(event);
    }
    Ok(events)
}

impl Ledger {
    /// Validate all input before dispatch. Decisions commit individually so that
    /// retries can resume after a storage failure without duplicating earlier runs.
    pub fn batch(&mut self, project: &Path, input: &str) -> Result<Vec<Receipt>> {
        self.batch_steps(project, input)?.collect()
    }

    /// Validate and bind the project now, then commit one decision per next().
    /// Dropping the iterator skips remaining events. Stop on the first storage error.
    pub fn batch_steps<'a>(
        &'a mut self,
        project: &Path,
        input: &str,
    ) -> Result<impl ExactSizeIterator<Item = Result<Receipt>> + use<'a>> {
        let events = parse(input)?;
        let project = project_path(project)?;
        Ok(events.into_iter().map(move |event| {
            let result = self.draft_in(&project, event.kind, &event.id, &event.values)?;
            Ok(Receipt {
                id: event.id,
                result,
            })
        }))
    }
}
