//! Bounded lexical hints only. No inferred link grants permission to run a test.
use super::{Candidate, Result, Row, candidates_in, identifier, imported_paths, search_at};
use serde::Serialize;
use std::{collections::HashSet, path::Path};

#[derive(Default, Serialize)]
pub(super) struct Trace {
    edges: Vec<Edge>,
    tests: Vec<Candidate>,
    truncated: bool,
}

#[derive(Serialize)]
struct Edge {
    callee: String,
    file: String,
    definition_line: usize,
    caller: String,
    caller_file: String,
    import_line: usize,
    call_line: usize,
}

impl Trace {
    fn discover(&mut self, rows: &[Row], name: &str, file: Option<&str>) {
        let suffix = format!(" import {name}");
        let definition = format!("def {name}(");
        let call = format!("return {name}(");
        for group in rows.chunk_by(|a, b| a.path == b.path) {
            let path = &group[0].path;
            if !path.ends_with(".py") {
                continue;
            }
            let wrappers: Vec<_> = group
                .windows(2)
                .filter_map(|pair| {
                    let [def, body] = pair else { return None };
                    let (caller, _) = def.excerpt.strip_prefix("def ")?.split_once('(')?;
                    (body.line == def.line + 1
                        && identifier(caller)
                        && caller.len() <= 256
                        && def.excerpt.trim_end().ends_with(':')
                        && body.excerpt.starts_with([' ', '\t'])
                        && body.excerpt.trim_start().starts_with(&call))
                    .then_some((caller, body))
                })
                .collect();
            if wrappers.is_empty() {
                continue;
            }
            for import in group {
                let Some(paths) = imported_paths(import, &suffix) else {
                    continue;
                };
                for target in rows.iter().filter(|r| {
                    file.is_none_or(|f| r.path == f)
                        && paths.contains(&r.path)
                        && r.excerpt.starts_with(&definition)
                }) {
                    for (caller, body) in wrappers
                        .iter()
                        .filter(|(_, body)| body.line > import.line + 1)
                    {
                        if self.edges.len() == 32 {
                            self.truncated = true;
                            return;
                        }
                        self.edges.push(Edge {
                            callee: name.into(),
                            file: target.path.clone(),
                            definition_line: target.line,
                            caller: (*caller).into(),
                            caller_file: path.clone(),
                            import_line: import.line,
                            call_line: body.line,
                        });
                    }
                }
            }
        }
    }
}

pub(super) async fn follow(
    root: &Path,
    base: &str,
    term: &str,
    rows: &mut Vec<Row>,
    remaining: &mut usize,
) -> Result<Trace> {
    let mut trace = Trace::default();
    trace.discover(rows, term, None);
    let mut seen = HashSet::new();
    let mut evidence: HashSet<_> = rows.iter().map(|r| (r.path.clone(), r.line)).collect();
    let mut cursor = 0;
    while let Some(edge) = trace.edges.get(cursor) {
        cursor += 1;
        let name = edge.caller.clone();
        let file = edge.caller_file.clone();
        if name == term || !seen.insert((file.clone(), name.clone())) {
            continue;
        }
        if seen.len() > 7 {
            trace.truncated = true;
            break;
        }
        let hits = search_at(root, &name, base, remaining).await?;
        let first = trace.edges.len();
        trace.discover(&hits, &name, Some(&file));
        // Other modules can define the same name. Only link the reached definition.
        let (tests, truncated) = candidates_in(&hits, &name, Some(&file));
        let space = 32 - trace.tests.len();
        trace.truncated |= truncated || tests.len() > space;
        let start = trace.tests.len();
        trace.tests.extend(tests.into_iter().take(space));
        for mut row in hits {
            if (row.path == file
                || trace.edges[first..]
                    .iter()
                    .any(|e| e.caller_file == row.path)
                || trace.tests[start..].iter().any(|t| t.test == row.path))
                && evidence.insert((row.path.clone(), row.line))
            {
                row.matched = row.excerpt.contains(term);
                rows.push(row);
            }
        }
    }
    Ok(trace)
}
