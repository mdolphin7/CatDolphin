//! Project-scoped, data-only recipes for exact numeric setting lookups.
use crate::{Error, Ledger, MemoryKey, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

const SEPARATORS: [&str; 3] = [" = ", ": ", "="];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Example {
    pub source: String,
    pub line: usize,
    pub answer: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Hit<'a> {
    pub line: usize,
    pub excerpt: &'a str,
    pub answer: &'a str,
}

pub struct SettingSkill {
    key: MemoryKey,
    field: String,
}

// Legacy rules contain only the delimiter. Neither allowed delimiter nor
// its predecessor can contain the history separator.
fn formats(rule: &str) -> Result<(&str, Option<&str>)> {
    let (active, previous) = rule
        .split_once('|')
        .map_or((rule, None), |(a, b)| (a, Some(b)));
    if !SEPARATORS.contains(&active)
        || previous.is_some_and(|p| p == active || !SEPARATORS.contains(&p))
    {
        return Err(Error::Invalid("unknown setting format"));
    }
    Ok((active, previous))
}

impl SettingSkill {
    pub fn new(project: &Path, field: &str) -> Result<Self> {
        if field.is_empty()
            || field.len() > 32
            || !field.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        {
            return Err(Error::Invalid(
                "expected a lowercase setting name of 1–32 letters or underscores",
            ));
        }
        Ok(Self {
            key: MemoryKey::setting(project, field)?,
            field: field.to_owned(),
        })
    }

    pub(crate) fn extract<'a>(field: &str, sep: &str, source: &'a str) -> Option<Hit<'a>> {
        let mut hit = None;
        for (i, excerpt) in source.lines().enumerate() {
            let Some(rest) = excerpt.trim_start().strip_prefix(field) else {
                continue;
            };
            if rest.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
                continue;
            }
            // A second occurrence in another format is still ambiguous.
            let answer = excerpt.strip_prefix(field)?.strip_prefix(sep)?;
            if hit.is_some()
                || !(1..=6).contains(&answer.len())
                || !answer.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            hit = Some(Hit {
                line: i + 1,
                excerpt,
                answer,
            });
        }
        hit
    }

    pub fn learn(&self, ledger: &mut Ledger, examples: &[Example; 3]) -> Result<()> {
        self.learn_for(ledger, examples, None)
    }

    /// Commit a validated rule and its optional training run outcome atomically.
    pub fn learn_for(
        &self,
        ledger: &mut Ledger,
        examples: &[Example; 3],
        run: Option<i64>,
    ) -> Result<()> {
        let [first, second, held_out] = examples;
        if examples.iter().any(|e| e.source.len() > 65536)
            || first.answer == second.answer
            || held_out.answer == first.answer
            || held_out.answer == second.answer
        {
            return Err(Error::Invalid(
                "expected three distinct values and bounded sources",
            ));
        }
        let verified = |sep: &str, e: &Example| {
            Self::extract(&self.field, sep, &e.source)
                .is_some_and(|h| h.line == e.line && h.answer == e.answer)
        };
        let separator = SEPARATORS
            .into_iter()
            .find(|s| verified(s, first) && verified(s, second))
            .ok_or(Error::Invalid(
                "examples do not establish a unique setting format",
            ))?;
        if !verified(separator, held_out) {
            return Err(Error::Invalid("held-out example failed"));
        }
        ledger.update_rule(&self.key, run, |current| {
            let Some(rule) = current else {
                return Ok(separator.to_owned());
            };
            let (active, _) = formats(rule)?;
            if active == separator {
                return Ok(rule.to_owned());
            }
            Ok(format!("{separator}|{active}"))
        })
    }

    pub fn apply<'a>(&self, ledger: &Ledger, source: &'a str) -> Result<Option<Hit<'a>>> {
        if source.len() > 65536 {
            return Err(Error::Invalid("source exceeds 64 KiB"));
        }
        let rule = ledger
            .recall(&self.key)?
            .ok_or(Error::Invalid("skill not found"))?;
        Ok(Self::extract(&self.field, formats(&rule)?.0, source))
    }

    pub fn rollback(&self, ledger: &mut Ledger) -> Result<()> {
        ledger.update_rule(&self.key, None, |current| {
            let rule = current.ok_or(Error::Invalid("skill not found"))?;
            let previous = formats(rule)?
                .1
                .ok_or(Error::Invalid("no previous format"))?;
            Ok(previous.to_owned())
        })
    }

    pub fn forget(&self, ledger: &mut Ledger) -> Result<bool> {
        ledger.forget(&self.key)
    }
}

#[test]
fn malformed_or_repeated_history_is_rejected() {
    for rule in ["", "unknown", "=|", "=|=", "=|: | = ", "=|invalid"] {
        assert!(formats(rule).is_err());
    }
}
