//! Project-scoped, data-only recipes for exact numeric setting lookups.
use crate::{Error, Ledger, MemoryKey, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

const SEPARATORS: [&str; 3] = [" = ", ": ", "="];

#[derive(Deserialize, Serialize)]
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

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Trial {
    pub training: [Example; 3],
    pub held_out: Vec<Example>,
    pub negative: Vec<String>,
}

#[derive(Serialize)]
pub struct Evaluation {
    pub evaluation_id: String,
    #[serde(skip)]
    baseline: String,
    pub separator: &'static str,
    pub total: usize,
    pub active_correct: usize,
    pub candidate_correct: usize,
    pub eligible: bool,
}

pub struct SettingSkill {
    key: MemoryKey,
    field: String,
}

// A rule lists up to three distinct separators in lookup order. Legacy rules
// with a single separator and optional rollback history remain valid.
fn valid_rule(rule: &str) -> bool {
    let mut seen = [false; SEPARATORS.len()];
    rule.split('+').all(|sep| {
        let Some(i) = SEPARATORS.iter().position(|s| *s == sep) else {
            return false;
        };
        !std::mem::replace(&mut seen[i], true)
    })
}

fn formats(rule: &str) -> Result<(&str, Option<&str>)> {
    let (active, previous) = rule
        .split_once('|')
        .map_or((rule, None), |(a, b)| (a, Some(b)));
    if !valid_rule(active) || previous.is_some_and(|p| p == active || !valid_rule(p)) {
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
        let separator = self.infer(examples)?;
        ledger.update_rule(&self.key, run, |current| {
            let Some(rule) = current else {
                return Ok(separator.to_owned());
            };
            let (active, _) = formats(rule)?;
            if active.split('+').any(|s| s == separator) {
                return Ok(rule.to_owned());
            }
            Ok(format!("{separator}|{active}"))
        })
    }

    fn infer(&self, examples: &[Example; 3]) -> Result<&'static str> {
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
        Ok(separator)
    }

    pub fn apply<'a>(&self, ledger: &Ledger, source: &'a str) -> Result<Option<Hit<'a>>> {
        if source.len() > 65536 {
            return Err(Error::Invalid("source exceeds 64 KiB"));
        }
        let rule = ledger
            .recall(&self.key)?
            .ok_or(Error::Invalid("skill not found"))?;
        Ok(self.lookup(formats(&rule)?.0, source))
    }

    fn lookup<'a>(&self, rule: &str, source: &'a str) -> Option<Hit<'a>> {
        rule.split('+')
            .find_map(|sep| Self::extract(&self.field, sep, source))
    }

    /// Score a fallback format without modifying the current project rule.
    pub fn evaluate(&self, ledger: &Ledger, trial: &Trial) -> Result<Evaluation> {
        let rule = ledger
            .recall(&self.key)?
            .ok_or(Error::Invalid("skill not found"))?;
        let active = formats(&rule)?.0;
        if !(2..=64).contains(&trial.held_out.len()) || !(1..=64).contains(&trial.negative.len()) {
            return Err(Error::Invalid(
                "expected 2–64 positives and 1–64 negative controls",
            ));
        }
        let mut seen = std::collections::HashSet::new();
        for source in trial
            .training
            .iter()
            .chain(&trial.held_out)
            .map(|e| &e.source)
            .chain(&trial.negative)
        {
            if source.len() > 65536
                || source.trim().is_empty()
                || !seen.insert(source.trim().replace("\r\n", "\n"))
            {
                return Err(Error::Invalid(
                    "expected distinct nonblank sources up to 64 KiB",
                ));
            }
        }
        let separator = self.infer(&trial.training)?;
        let mut active_correct = 0;
        let mut candidate_correct = 0;
        for e in &trial.held_out {
            let matches = |sep: &str| {
                Self::extract(&self.field, sep, &e.source)
                    .is_some_and(|h| h.line == e.line && h.answer == e.answer)
            };
            if !SEPARATORS.iter().any(|s| matches(s)) {
                return Err(Error::Invalid("invalid held-out label"));
            }
            let prior = active.split('+').any(matches);
            active_correct += usize::from(prior);
            candidate_correct += usize::from(prior || matches(separator));
        }
        let improved = active_correct > 0 && candidate_correct > active_correct;
        let mut controls_passed = true;
        for source in &trial.negative {
            let prior = self.lookup(active, source).is_none();
            active_correct += usize::from(prior);
            let abstained = prior && Self::extract(&self.field, separator, source).is_none();
            controls_passed &= abstained;
            candidate_correct += usize::from(abstained);
        }
        let total = trial.held_out.len() + trial.negative.len();
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        serde_json::to_writer(
            &mut digest,
            &("trial-v1", self.key.scope(), &self.field, &rule, trial),
        )?;
        Ok(Evaluation {
            evaluation_id: format!("{:x}", digest.finalize()),
            baseline: rule,
            separator,
            total,
            active_correct,
            candidate_correct,
            eligible: improved && controls_passed,
        })
    }

    /// Recheck the supplied examples and compare the saved rule under the write lock.
    pub fn promote(&self, ledger: &mut Ledger, trial: &Trial, evaluation_id: &str) -> Result<()> {
        let score = self.evaluate(ledger, trial)?;
        if score.evaluation_id != evaluation_id || !score.eligible {
            return Err(Error::Invalid(
                "evaluation mismatch or ineligible candidate",
            ));
        }
        ledger.update_rule(&self.key, None, |current| {
            if current != Some(score.baseline.as_str()) {
                return Err(Error::Invalid("skill changed during evaluation"));
            }
            let active = formats(&score.baseline)?.0;
            Ok(format!("{active}+{}|{active}", score.separator))
        })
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
    for rule in [
        "",
        "unknown",
        "=|",
        "=|=",
        "=|: | = ",
        "=|invalid",
        "=+=",
        "=+",
        "=|=+=",
        "=+bad",
    ] {
        assert!(formats(rule).is_err());
    }
}
