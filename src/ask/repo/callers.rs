//! Bounded lexical hints only. No inferred link grants permission to run a test.
use super::{Candidate, Result, Row, candidates_in, identifier, imported_paths, search_at};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Default, Serialize)]
pub(super) struct Trace {
    edges: Vec<Edge>,
    tests: Vec<Candidate>,
    truncated: bool,
    #[serde(skip)]
    ambiguous_module: bool,
}

#[derive(Serialize)]
struct Edge {
    callee: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    alias: Option<String>,
    file: String,
    definition_line: usize,
    caller: String,
    caller_file: String,
    import_line: usize,
    call_line: usize,
}

// Alias links require a nearby wrapper with no intervening statement. Treat
// other visible uses of the local name (including parameters) as ambiguous.
fn local_call(group: &[Row], index: usize, body: &Row, alias: &str) -> bool {
    let import = &group[index];
    if body.line > import.line + 3 || group.get(index + 2).is_none_or(|r| r.line != body.line) {
        return false;
    }
    body.excerpt.contains(')')
        && !body.excerpt.contains(';')
        && single_use(group, &import.path, import.line, alias)
}

fn single_use(rows: &[Row], file: &str, excluded: usize, name: &str) -> bool {
    rows.iter()
        .filter(|r| r.path == file && r.line != excluded)
        .flat_map(|r| {
            r.excerpt
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        })
        .filter(|word| *word == name)
        .take(2)
        .count()
        == 1
}

// Restrict the opt-in check to simple physical lines. Skip strings,
// comments and possible continuations instead of trying to parse Python.
fn simple_line(text: &str) -> bool {
    let mut depth = 0;
    for c in text.trim_end().chars() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            ' ' | '\t' | '_' | '.' | ',' | '+' | '-' | '*' | '/' | '%' | '=' | '<' | '>' | '!' => {}
            _ if c.is_ascii_alphanumeric() => (),
            _ => return false,
        }
    }
    depth == 0
        && text
            .trim_end()
            .ends_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | ')'))
}

impl Trace {
    pub(super) fn links(&self) -> impl Iterator<Item = (&str, &str, usize)> {
        self.edges
            .iter()
            .map(|e| (e.caller.as_str(), e.caller_file.as_str(), e.call_line))
    }

    // Zero-based evidence rows. This checks visible lexical links only.
    pub(super) fn endpoints(&self, rows: &[Row]) -> Option<[usize; 2]> {
        let [test] = self.tests.as_slice() else {
            return None;
        };
        let first = self.edges.first()?;
        let mut node = (&first.file, first.definition_line, &first.callee);
        let mut seen = HashSet::new();
        if self.truncated || self.ambiguous_module || test.ambiguous_module {
            return None;
        }
        for edge in &self.edges {
            if node != (&edge.file, edge.definition_line, &edge.callee)
                || !seen.insert(node.2)
                || !single_use(
                    rows,
                    &edge.caller_file,
                    edge.import_line,
                    edge.alias.as_ref().unwrap_or(node.2),
                )
            {
                return None;
            }
            node = (&edge.caller_file, edge.call_line - 1, &edge.caller);
        }
        if node.0 != &test.file
            || node.1 != test.definition_line
            || !seen.insert(node.2)
            || !single_use(rows, &test.test, test.import_line, node.2)
        {
            return None;
        }
        // ASCII word counts cannot detect normalized Python identifiers,
        // decorators or star imports. Check visible suffixes too.
        if rows.iter().any(|r| {
            (r.path == test.test
                || r.path == first.file
                || self.edges.iter().any(|e| e.caller_file == r.path))
                && (!r.excerpt.is_ascii()
                    || r.excerpt.contains(['\\', '@', '\r', '\x0c'])
                    || (r.excerpt.contains("import") && r.excerpt.contains('*')))
        }) {
            return None;
        }
        let mut source = None;
        for name in seen {
            let mut defs = rows.iter().filter(|r| {
                if !r.path.ends_with(".py") {
                    return false;
                }
                let mut words = r
                    .excerpt
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .filter(|s| !s.is_empty())
                    .skip_while(|s| *s == "async");
                words.next() == Some("def") && words.next() == Some(name.as_str())
            });
            let def = defs.next()?;
            if defs.next().is_some()
                || !single_use(rows, &def.path, 0, name)
                || !def.excerpt.trim_end().ends_with("):")
            {
                return None;
            }
            let index = rows
                .iter()
                .position(|r| r.path == def.path && r.line == def.line + 1)?;
            let body = &rows[index].excerpt;
            let value = body.trim_start().strip_prefix("return ")?;
            if !rows[index].simple_prefix || !body.starts_with([' ', '\t']) || !simple_line(value) {
                return None;
            }
            if name == &first.callee {
                source = Some(index);
            }
        }
        let source = source?;
        let target = rows
            .iter()
            .position(|r| r.path == test.test && r.line == test.assertion_line)?;
        if source == target || !rows[target].simple_prefix || !simple_line(&rows[target].excerpt) {
            return None;
        }
        Some([source, target])
    }

    fn discover(&mut self, rows: &[Row], name: &str, file: Option<&str>) {
        let suffix = format!(" import {name}");
        let definition = format!("def {name}(");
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
                    let (called, _) = body
                        .excerpt
                        .trim_start()
                        .strip_prefix("return ")?
                        .split_once('(')?;
                    (body.line == def.line + 1
                        && identifier(caller)
                        && caller.len() <= 256
                        && def.excerpt.trim_end().ends_with(':')
                        && body.excerpt.starts_with([' ', '\t'])
                        && identifier(called))
                    .then_some((caller, called, body))
                })
                .collect();
            if wrappers.is_empty() {
                continue;
            }
            for (index, import) in group.iter().enumerate() {
                let alias = import
                    .excerpt
                    .trim_end()
                    .rsplit_once(" as ")
                    .map(|(_, a)| a);
                let paths = match alias {
                    Some(a) if identifier(a) && a.len() <= 256 => {
                        imported_paths(import, &format!("{suffix} as {a}"))
                    }
                    Some(_) => continue,
                    None => imported_paths(import, &suffix),
                };
                let Some(paths) = paths else {
                    continue;
                };
                let linked: Vec<_> = wrappers
                    .iter()
                    .filter_map(|&(caller, called, body)| {
                        (called == alias.unwrap_or(name)
                            && body.line > import.line + 1
                            && alias.is_none_or(|a| local_call(group, index, body, a)))
                        .then_some((caller, body.line))
                    })
                    .collect();
                if linked.is_empty() {
                    continue;
                }
                for target in rows.iter().filter(|r| {
                    file.is_none_or(|f| r.path == f)
                        && paths.contains(&r.path)
                        && r.excerpt.starts_with(&definition)
                }) {
                    self.ambiguous_module |= rows
                        .iter()
                        .any(|r| r.path != target.path && paths.contains(&r.path));
                    for &(caller, call_line) in &linked {
                        if self.edges.len() == 32 {
                            self.truncated = true;
                            return;
                        }
                        self.edges.push(Edge {
                            callee: name.into(),
                            alias: alias.map(str::to_owned),
                            file: target.path.clone(),
                            definition_line: target.line,
                            caller: caller.into(),
                            caller_file: path.clone(),
                            import_line: import.line,
                            call_line,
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
    let mut evidence: HashMap<_, _> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| ((r.path.clone(), r.line), i))
        .collect();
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
        let (tests, truncated) = candidates_in(&hits, &name, Some(&file), false);
        let space = 32 - trace.tests.len();
        trace.truncated |= truncated || tests.len() > space;
        let start = trace.tests.len();
        trace.tests.extend(tests.into_iter().take(space));
        for mut row in hits {
            if row.path == file
                || trace.edges[first..]
                    .iter()
                    .any(|e| e.caller_file == row.path)
                || trace.tests[start..].iter().any(|t| t.test == row.path)
            {
                // Same pinned line, but a later search may cover its full prefix.
                let index = *evidence
                    .entry((row.path.clone(), row.line))
                    .or_insert(rows.len());
                if let Some(existing) = rows.get_mut(index) {
                    existing.simple_prefix |= row.simple_prefix;
                } else {
                    row.matched = row.excerpt.contains(term);
                    rows.push(row);
                }
            }
        }
    }
    Ok(trace)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trace(source: &str) -> Trace {
        let mut rows = Vec::new();
        for (path, text) in [("src/lib.py", "def scale(x):"), ("wrapper.py", source)] {
            for (index, line) in text
                .lines()
                .enumerate()
                .filter(|(_, s)| !s.trim().is_empty())
            {
                rows.push(Row {
                    path: path.into(),
                    line: index + 1,
                    excerpt: line.into(),
                    matched: line.contains("scale"),
                    cited: false,
                    simple_prefix: true,
                });
            }
        }
        let mut trace = Trace::default();
        trace.discover(&rows, "scale", None);
        trace
    }

    #[test]
    fn aliases_require_an_unambiguous_local_direct_call() {
        let import = "from lib import scale as calc";
        let wrapper = "def price(x):\n    return calc(x)";
        let valid = trace(&format!("{import}\n\n{wrapper}"));
        assert_eq!(valid.edges.len(), 1);
        assert_eq!(valid.edges[0].alias.as_deref(), Some("calc"));
        for prefix in [
            "from .lib import scale as calc",
            "from other import scale as calc",
            "from lib import scale, tax as calc",
            "from lib import scale as calc, tax",
            "from lib import scale as calc.member",
            "from lib import scale as 9calc",
            "from lib import scale as calc # comment",
            "    from lib import scale as calc",
            "from lib import scale as calc\ncalc = other",
            "from lib import scale as calc\n\n\n",
            "from other import tax as calc\nfrom lib import scale as calc",
        ] {
            assert!(
                trace(&format!("{prefix}\n{wrapper}")).edges.is_empty(),
                "{prefix}"
            );
        }
        for body in [
            "def price(calc):\n    return calc(1)",
            "def calc(x):\n    return calc(x)",
            "def price(x):\n    return calc(x)\ncalc = other",
            "def price(x):\n    return calc(x); calc = other",
            "def price(x):\n    return calc((calc := x))",
            "def price(x):\n    return scale(x)",
            "def price(x):\n    return calc_extra(x)",
            "def price(x):\n    return calc(\n        x)",
            "def price(x):\n    return obj.calc(x)",
            "def price(x):\n    x += 1\n    return calc(x)",
        ] {
            assert!(
                trace(&format!("{import}\n{body}")).edges.is_empty(),
                "{body}"
            );
        }
    }
}
