//! Read-only tools over captured lines. Only returned excerpts can support answers.
use super::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) const EXCERPT_CHARS: usize = 512;
const PAGE_CHARS: usize = 8 * EXCERPT_CHARS;

#[derive(Serialize)]
pub(super) struct Origin {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    pub file: usize,
    pub source_sha256: String,
}
#[derive(Serialize)]
pub(super) struct Evidence {
    #[serde(flatten)]
    pub(super) origin: Option<Origin>,
    pub(super) line: usize,
    pub(super) excerpt: String,
}
pub(super) struct Page {
    pub matches: Vec<Evidence>,
    pub next_start: Option<usize>,
}

pub(super) fn row_numbers(numbers: &str, count: usize) -> Result<Vec<usize>> {
    let mut selected = Vec::new();
    for part in numbers.split(',') {
        let index = part
            .parse::<usize>()
            .map_err(|_| "invalid evidence number")?;
        if !part.bytes().all(|b| b.is_ascii_digit())
            || !(1..=count).contains(&index)
            || selected.len() == 8
            || selected.contains(&index)
        {
            return Err("choose 1-8 distinct evidence numbers".into());
        }
        selected.push(index);
    }
    Ok(selected)
}

pub(super) struct Source<'a> {
    lines: Vec<&'a str>,
    selected: Option<&'a [usize]>,
    seen: BTreeMap<usize, String>,
    propose: bool,
}
impl<'a> Source<'a> {
    pub(super) fn new(data: &'a str, propose: bool) -> Self {
        Self {
            lines: data.lines().collect(),
            selected: None,
            seen: BTreeMap::new(),
            propose,
        }
    }
    pub(super) fn review(data: &'a str, selected: Option<&'a [usize]>) -> Self {
        Self {
            selected,
            ..Self::new(data, false)
        }
    }
    pub(super) fn append(&mut self, data: &'a str) {
        self.lines.extend(data.lines());
    }
    pub(super) fn line_count(&self) -> usize {
        self.lines.len()
    }
    pub(super) fn selectable(&self, index: usize) -> bool {
        index
            .checked_sub(1)
            .and_then(|i| self.lines.get(i))
            .is_some_and(|line| !line.trim().is_empty() && line.chars().count() <= EXCERPT_CHARS)
    }
    // Keep the operator's order. Only complete tool results count as observations.
    pub(super) fn observed_rows(&self) -> Vec<usize> {
        self.selected
            .unwrap_or_default()
            .iter()
            .copied()
            .filter(|i| {
                self.seen
                    .get(i)
                    .is_some_and(|text| text == self.lines[*i - 1])
            })
            .collect()
    }
    pub(super) fn has_unseen(&self) -> bool {
        self.seen.len() < self.selected.map_or(self.lines.len(), <[usize]>::len)
    }

    pub(super) fn observe(&mut self, start: usize, needle: &str) -> Result<Page> {
        if start == 0 || start > self.lines.len() {
            return Err("line outside the file".into());
        }
        let mut items = vec![];
        let mut remaining = PAGE_CHARS;
        let mut next_start = None;
        for (i, line) in self.lines.iter().enumerate().skip(start - 1) {
            if self.selected.is_some_and(|rows| !rows.contains(&(i + 1))) {
                continue;
            }
            let Some(offset) = line.find(needle) else {
                continue;
            };
            // Look ahead without marking an unseen line as evidence.
            if items.len() == 8 {
                next_start = Some(i + 1);
                break;
            }
            // A proposal may spend the page budget on one whole line. Never
            // promote an unseen suffix to evidence merely because a prefix matched.
            let limit = if self.propose {
                PAGE_CHARS
            } else {
                EXCERPT_CHARS
            };
            let excerpt = if line.chars().nth(limit).is_none() {
                (*line).to_owned()
            } else if line[..offset].chars().take(257).count() > 256 {
                line[offset..].chars().take(EXCERPT_CHARS).collect()
            } else {
                line.chars().take(EXCERPT_CHARS).collect()
            };
            let chars = excerpt.chars().count();
            if chars > remaining {
                next_start = Some(i + 1);
                break;
            }
            remaining -= chars;
            self.seen.insert(i + 1, excerpt.clone());
            items.push(Evidence {
                origin: None,
                line: i + 1,
                excerpt,
            });
        }
        Ok(Page {
            matches: items,
            next_start,
        })
    }

    // Suggest only a literal already visible on this page. Never mark its target seen.
    pub(super) fn reference(&self, page: &Page) -> Option<&str> {
        if self.selected.is_some() {
            return None;
        }
        for item in &page.matches {
            if !self.complete(item) {
                continue;
            }
            let Some((_, key)) = self.lines[item.line - 1].split_once(" = ") else {
                continue;
            };
            // Leave two bytes for the assignment suffix in the 256-byte search limit.
            if key.len() > 254
                || !key.starts_with(|c: char| c.is_ascii_alphabetic())
                || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                continue;
            }
            let mut defs = self.lines.iter().enumerate().filter(|(_, line)| {
                line.strip_prefix(key)
                    .is_some_and(|tail| tail.starts_with(" = "))
            });
            if let Some((i, _)) = defs.next()
                && !self.seen.contains_key(&(i + 1))
                && defs.next().is_none()
            {
                return Some(key);
            }
        }
        None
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
                origin: None,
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
    pub(super) fn complete(&self, item: &Evidence) -> bool {
        self.lines[item.line - 1] == item.excerpt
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
                    origin: None,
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
    fn review_selection_preserves_sparse_indices_for_reads_and_searches() {
        let mut source = Source::review("hidden = 7\nx = hidden\nother\nvalue", Some(&[2, 4]));
        let page = source.observe(1, "x =").unwrap();
        assert_eq!(page.matches[0].line, 2);
        assert_eq!(source.reference(&page), None);
        assert_eq!(source.observed_rows(), [2]);
        assert!(source.has_unseen());
        assert!(source.observe(1, "hidden =").unwrap().matches.is_empty());
        assert!(source.citations(vec![4]).is_err());
        assert_eq!(source.observe(3, "").unwrap().matches[0].line, 4);
        assert!(!source.has_unseen());
        assert_eq!(source.observed_rows(), [2, 4]);
        assert!(source.citations(vec![1]).is_err());
        assert!(source.citations(vec![2, 4]).is_ok());
    }

    #[test]
    fn references_need_complete_evidence_and_a_unique_unseen_target() {
        for other in [
            "",
            "alias_more = 1",
            "other_alias = 1",
            "alias = 1\nalias = 2",
        ] {
            let text = format!("entry = alias\n{other}");
            let mut source = Source::new(&text, false);
            let page = source.observe(1, "entry").unwrap();
            assert_eq!(source.reference(&page), None);
        }
        for key in ["", "1", "a b", "bad\"key", &"x".repeat(255)] {
            let text = format!("entry = {key}\n{key} = 1");
            let mut source = Source::new(&text, false);
            let page = source.observe(1, "entry").unwrap();
            assert_eq!(source.reference(&page), None);
        }
        let text = format!("{} = alias_hidden\nalias = 1", "x".repeat(504));
        let mut source = Source::new(&text, false);
        let page = source.observe(1, "xxx").unwrap();
        assert_eq!(source.reference(&page), None);
    }

    #[test]
    fn a_hint_never_grants_a_citation_or_repeats_a_cycle() {
        let mut source = Source::new("entry = alias\nalias = entry", false);
        let first = source.observe(1, "entry =").unwrap();
        assert_eq!(source.reference(&first), Some("alias"));
        assert!(source.citations(vec![2]).is_err());
        let second = source.observe(1, "alias =").unwrap();
        assert_eq!(source.reference(&second), None);
        assert_eq!(source.reference(&first), None);
    }

    #[test]
    fn exactly_eight_matches_and_empty_search_are_terminal() {
        let text = "hit\n".repeat(8);
        let mut source = Source::new(&text, false);
        assert!(source.observe(0, "hit").is_err());
        assert!(source.observe(9, "hit").is_err());
        assert!(source.observe(1, "no hits").unwrap().matches.is_empty());
        let page = source.observe(1, "hit").unwrap();
        assert!(page.next_start.is_none());
    }
}
