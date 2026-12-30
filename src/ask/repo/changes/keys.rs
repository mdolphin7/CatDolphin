//! Compare literal spellings on operator-selected lines. No inferred data flow.
use super::{Citation, Result, Serialize, json};
use crate::ask::identifier;

fn key(text: &str) -> Option<&str> {
    let quote = text.chars().next()?;
    let name = text.strip_prefix(quote)?.strip_suffix(quote)?;
    (matches!(quote, '\'' | '"') && identifier(name) && name != "__proto__").then_some(name)
}

// A producer writes a single field, a consumer reads one, and an adapter does both.
fn fields<'a>(path: &str, line: &'a str) -> Option<(Option<&'a str>, Option<&'a str>)> {
    let text = line.trim();
    let (expr, parameter) = if path.ends_with(".py") {
        (text.strip_prefix("return ")?, None)
    } else {
        if ![".js", ".ts", ".tsx"].iter().any(|ext| path.ends_with(ext)) {
            return None;
        }
        let (name, rest) = text.strip_prefix("export const ")?.split_once(" = ")?;
        let (arg, body) = rest.strip_suffix(';')?.split_once(" => ")?;
        if !identifier(name) || !identifier(arg) {
            return None;
        }
        // Unparenthesized braces in an arrow body start a block.
        if body.starts_with('{') {
            return None;
        }
        (
            body.strip_prefix('(')
                .and_then(|s| s.strip_suffix(')'))
                .unwrap_or(body),
            Some(arg),
        )
    };
    let (write, value) = if let Some(object) = expr.strip_prefix('{') {
        let (field, value) = object.strip_suffix('}')?.split_once(':')?;
        (Some(key(field.trim())?), value.trim())
    } else {
        (None, expr)
    };
    let (var, read) = if let Some((var, field)) = value.split_once('[') {
        (var, Some(key(field.strip_suffix(']')?)?))
    } else {
        (value, None)
    };
    ((read.is_some() || write.is_some())
        && identifier(var)
        && parameter.is_none_or(|arg| arg == var))
    .then_some((read, write))
}

#[derive(Serialize)]
struct Link<'a> {
    side: &'static str,
    from: usize,
    to: usize,
    written: &'a str,
    read: &'a str,
    equal: bool,
}

pub(super) fn render(preview: &super::Preview, numbers: &str, json: bool) -> Result<Vec<u8>> {
    let (_, rows) = preview.context(false, None)?;
    let selected = super::select_rows(numbers, &rows)?;
    let evidence: Vec<_> = selected.iter().map(|i| &rows[i - 1]).collect();
    let invalid = "expected 2-4 distinct files with changed before,after pairs in flow order";
    let (pairs, remainder) = evidence.as_chunks::<2>();
    if pairs.len() < 2 || !remainder.is_empty() {
        return Err(invalid.into());
    }
    let mut paths = std::collections::HashSet::new();
    for pair in pairs {
        if pair[0].side != "before"
            || pair[1].side != "after"
            || pair[0].path != pair[1].path
            || !paths.insert(pair[0].path)
            || pair.iter().any(|e| !e.row.changed)
        {
            return Err(invalid.into());
        }
    }
    let mut links = Vec::new();
    for offset in 0..2 {
        let mut previous: Option<(&Citation<'_>, &str)> = None;
        for (stage, pair) in pairs.iter().enumerate() {
            let row = pair[offset];
            let unsupported = "unsupported literal field expression or stage order";
            let (read, write) = fields(row.path, &row.row.text).ok_or(unsupported)?;
            if read.is_some() != (stage > 0) || write.is_some() != (stage + 1 < pairs.len()) {
                return Err(unsupported.into());
            }
            if let Some((source, written)) = previous {
                let read = read.ok_or(unsupported)?;
                links.push(Link {
                    side: row.side,
                    from: source.index,
                    to: row.index,
                    written,
                    read,
                    equal: written == read,
                });
            }
            previous = write.map(|name| (row, name));
        }
    }
    if json {
        let mut data = serde_json::to_vec(&json!({"base":preview.base,"head":preview.head,
            "omitted":preview.omitted,"links":links,"evidence":evidence}))?;
        data.push(b'\n');
        return Ok(data);
    }
    let mut text = format!(
        "Literal keys only | {} -> {} | Omitted files: {}\n",
        preview.base, preview.head, preview.omitted
    );
    for row in evidence {
        text.push_str(&format!(
            "[{}] {} {}:{} | {:?}\n",
            row.index, row.side, row.path, row.row.line, row.row.text
        ));
    }
    for link in links {
        let relation = if link.equal { "==" } else { "!=" };
        text.push_str(&format!(
            "{} [{}] {} {relation} [{}] {}\n",
            link.side, link.from, link.written, link.to, link.read
        ));
    }
    Ok(text.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::fields;

    #[test]
    fn accepts_only_direct_literal_shapes() {
        assert_eq!(
            fields("a.py", "    return {'label': item[\"origin\"]}\r\n"),
            Some((Some("origin"), Some("label")))
        );
        assert_eq!(
            fields("a.ts", "export const map = x => ({'out': x['in']});"),
            Some((Some("in"), Some("out")))
        );
        for line in [
            "return {key: x}",
            "return {'x': a, 'y': b}",
            "return {'x': fn(a)}",
            "return x[key]",
            "return x['a']['b']",
            "return x['a'] # comment",
            "return x['a\\nb']",
            "return x['a'] or x['b']",
            "return {'x': x['y']} if ok else {}",
            "return x",
            "# return x['a']",
        ] {
            assert!(fields("m.py", line).is_none(), "{line}");
        }
        for line in [
            "export const map = x => {'a': x};",
            "export const map = x => ({'__proto__': x});",
            "export const map = x => y['a'];",
            "export const map = x => x[field];",
        ] {
            assert!(fields("m.js", line).is_none(), "{line}");
        }
        assert!(fields("m.rs", "return x['a']").is_none());
    }
}
