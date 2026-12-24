//! Read-only tools over a single snapshot. Only returned excerpts can support answers.
use super::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Serialize)]
pub(super) struct Evidence {
    pub(super) line: usize,
    pub(super) excerpt: String,
}
pub(super) struct Source<'a> {
    lines: Vec<&'a str>,
    seen: BTreeMap<usize, String>,
}
impl<'a> Source<'a> {
    pub(super) fn new(data: &'a str) -> Self {
        Self {
            lines: data.lines().collect(),
            seen: BTreeMap::new(),
        }
    }
    pub(super) fn line_count(&self) -> usize {
        self.lines.len()
    }
    pub(super) fn has_unseen(&self) -> bool {
        self.seen.len() < self.lines.len()
    }

    pub(super) fn observe(&mut self, start: usize, needle: &str) -> Result<Value> {
        if start == 0 || start > self.lines.len() {
            return Err("line outside the file".into());
        }
        let mut items = vec![];
        let mut next_start = None;
        for (i, line) in self.lines.iter().enumerate().skip(start - 1) {
            let Some(offset) = line.find(needle) else {
                continue;
            };
            // Look ahead without marking an unseen line as evidence.
            if items.len() == 8 {
                next_start = Some(i + 1);
                break;
            }
            // A hit on a long line should include the match, even past the first 512 characters.
            let excerpt: String = if line[..offset].chars().take(257).count() > 256 {
                line[offset..].chars().take(512).collect()
            } else {
                line.chars().take(512).collect()
            };
            self.seen.insert(i + 1, excerpt.clone());
            items.push(Evidence {
                line: i + 1,
                excerpt,
            });
        }
        Ok(
            json!({"total_lines":self.lines.len(),"matches":items,"has_more":next_start.is_some(),"next_start":next_start}),
        )
    }
    pub(super) fn original(
        &self,
        start: usize,
        end: usize,
        replacement: &[String],
    ) -> Result<Vec<Evidence>> {
        if start == 0 || end < start || end - start >= 8 || end > self.lines.len() {
            return Err("invalid replacement range".into());
        }
        if !(1..=8).contains(&replacement.len())
            || replacement
                .iter()
                .any(|line| line.chars().any(|c| c.is_control() && c != '\t'))
        {
            return Err("invalid replacement lines".into());
        }
        let before = &self.lines[start - 1..end];
        if before == replacement {
            return Err("replacement makes no change".into());
        }
        if (start..=end).any(|i| self.seen.get(&i).map(String::as_str) != Some(self.lines[i - 1])) {
            return Err("replacement requires fully observed lines".into());
        }
        Ok((start..=end)
            .map(|line| Evidence {
                line,
                excerpt: self.lines[line - 1].to_string(),
            })
            .collect())
    }
    // Range and replacement were checked by original(). Build a disposable candidate.
    pub(super) fn json_error(
        &self,
        start: usize,
        end: usize,
        replacement: &[String],
    ) -> Option<Value> {
        let mut lines = self.lines.clone();
        lines.splice(start - 1..end, replacement.iter().map(String::as_str));
        serde_json::from_str::<Value>(&lines.join("\n")).err().map(|err| {
            json!({"error":"invalid JSON in proposed document", "line":err.line(),"column":err.column()})
        })
    }
    pub(super) fn citations(&self, lines: Vec<usize>) -> Result<Vec<Evidence>> {
        if !(1..=8).contains(&lines.len()) {
            return Err("expected 1 to 8 citations".into());
        }
        lines
            .into_iter()
            .map(|line| {
                let excerpt = self
                    .seen
                    .get(&line)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("citation was not observed")?;
                Ok(Evidence {
                    line,
                    excerpt: excerpt.clone(),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exactly_eight_matches_and_empty_search_are_terminal() {
        let text = "hit\n".repeat(8);
        let mut source = Source::new(&text);
        assert!(source.observe(0, "hit").is_err());
        assert!(source.observe(9, "hit").is_err());
        assert_eq!(source.observe(1, "no hits").unwrap()["matches"], json!([]));
        let page = source.observe(1, "hit").unwrap();
        assert_eq!(page["has_more"], false);
        assert!(page["next_start"].is_null());
    }
}
