//! Read-only inspection of captured document lines, independent of model observations.
use super::{Documents, Result, source};
use serde::Serialize;
use serde_json::json;

#[derive(Serialize)]
struct DocumentRow<'a> {
    index: usize,
    file: usize,
    line: usize,
    excerpt: &'a str,
    source_sha256: &'a str,
}

#[derive(Serialize)]
struct Link<'a> {
    from: usize,
    to: usize,
    shared: Vec<&'a str>,
}

fn words(text: &str) -> std::collections::BTreeSet<&str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
        .collect()
}

impl Documents<'_> {
    fn rows(&self) -> impl Iterator<Item = DocumentRow<'_>> {
        self.files
            .iter()
            .enumerate()
            .flat_map(|(file, snapshot)| {
                snapshot
                    .data
                    .lines()
                    .enumerate()
                    .map(move |(line, excerpt)| (file, line, excerpt))
            })
            .enumerate()
            .map(|(index, (file, line, excerpt))| DocumentRow {
                index: index + 1,
                file: file + 1,
                line: line + 1,
                excerpt,
                source_sha256: &self.hashes[file],
            })
    }

    pub(super) fn find(&self, needle: &str, json: bool) -> Result<()> {
        if needle.is_empty() || needle.len() > 256 {
            return Err("expected a literal of 1-256 bytes".into());
        }
        let hits: Vec<_> = self
            .rows()
            .filter(|row| row.excerpt.contains(needle))
            .take(33)
            .collect();
        self.publish_rows(&hits, false, json)
    }

    pub(super) fn links(&self, numbers: &str, json: bool) -> Result<()> {
        let indices = source::row_numbers(numbers, self.total)?;
        if indices.len() < 2 {
            return Err("choose at least two document rows".into());
        }
        let mut rows: Vec<_> = self.rows().filter(|r| indices.contains(&r.index)).collect();
        rows.sort_by_key(|row| indices.iter().position(|&i| i == row.index));
        if rows.len() != indices.len() || rows.iter().any(|r| r.excerpt.trim().is_empty()) {
            return Err("choose nonblank document rows".into());
        }
        self.publish_rows(&rows, true, json)
    }

    fn publish_rows(&self, rows: &[DocumentRow<'_>], compare: bool, json: bool) -> Result<()> {
        if rows.len() > 32
            || rows
                .iter()
                .any(|r| r.excerpt.chars().count() > source::EXCERPT_CHARS)
        {
            return Err("too many matches or matching line too long".into());
        }
        let mut links = Vec::new();
        if compare {
            for pair in rows.windows(2) {
                let shared = words(pair[0].excerpt)
                    .intersection(&words(pair[1].excerpt))
                    .copied()
                    .collect();
                links.push(Link {
                    from: pair[0].index,
                    to: pair[1].index,
                    shared,
                });
            }
        }
        let bytes = if json {
            let report = if compare {
                json!({"rows":rows,"links":links})
            } else {
                json!({"matches":rows})
            };
            let mut data = serde_json::to_vec(&report)?;
            data.push(b'\n');
            data
        } else {
            let mut text = if compare {
                String::from("Local word overlap only. Ordinary questions use all files.\n")
            } else {
                format!(
                    "Local matches: {}. Ordinary questions use all files.\n",
                    rows.len()
                )
            };
            for row in rows {
                text.push_str(&format!(
                    "[{}] File {}:{} | {:?}\n",
                    row.index, row.file, row.line, row.excerpt
                ));
            }
            for link in links {
                text.push_str(&format!(
                    "[{}] -> [{}] shared: {:?}\n",
                    link.from, link.to, link.shared
                ));
            }
            text.into_bytes()
        };
        if bytes.len() > 65536 {
            return Err("local matches too large".into());
        }
        self.check_outputs()?;
        crate::output::publish(bytes, ())?;
        Ok(())
    }
}
