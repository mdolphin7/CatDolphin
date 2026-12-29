//! Compare two displayed integer literals. Never evaluate source expressions.
use super::{Command, Path, Result, Row, Serialize, Side, Stdio, capture};
use std::cmp::Ordering;

const UNSUPPORTED: &str = "expected two unambiguous, standalone integer getters";

#[derive(Serialize)]
pub(super) struct Comparison {
    operands: [Operand; 2],
    order: &'static str,
}

#[derive(Serialize)]
struct Operand {
    identifier: String,
    value: u64,
    evidence: usize,
}

fn literal(blob: &str, name: &str, python: bool) -> Option<u64> {
    // The CLI already validates ASCII identifiers. Module bindings have
    // additional language-specific restrictions, including strict-mode JS.
    let forbidden = if python {
        "False None True __debug__ __peg_parser__ and as assert async await break class continue def del \
         elif else except finally for from global if import in is lambda nonlocal not or \
         pass raise return try while with yield"
    } else {
        "arguments await break case catch class const continue debugger default delete do \
         else enum eval export extends false finally for function if implements import in \
         instanceof interface let new null package private protected public return static \
         super switch this throw true try typeof var void while with yield"
    };
    if forbidden.split_ascii_whitespace().any(|word| word == name) {
        return None;
    }
    let mut lines = blob.lines();
    let header = lines.next()?;
    let body = lines
        .next()?
        .strip_prefix([' ', '\t'])?
        .trim_start_matches([' ', '\t'])
        .strip_prefix("return ")?;
    let digits = if python {
        if header != format!("def {name}():") {
            return None;
        }
        body
    } else {
        if (header != format!("export function {name}() {{")
            && header != format!("export async function {name}() {{"))
            || lines.next()? != "}"
        {
            return None;
        }
        body.strip_suffix(';')?
    };
    let value = digits.parse::<u64>().ok()?;
    (lines.next().is_none() && digits == value.to_string() && value < (1 << 53)).then_some(value)
}

async fn operand(
    root: &Path,
    base: &str,
    rows: &[Row],
    side: &Side,
    remaining: &mut usize,
) -> Result<Operand> {
    let &[header, evidence] = side.evidence.as_slice() else {
        return Err(UNSUPPORTED.into());
    };
    let row = &rows[header - 1];
    let body = &rows[evidence - 1];
    if row.line != 1 || body.matched {
        return Err(UNSUPPORTED.into());
    }
    // Grep context alone cannot rule out a distant suffix or rebinding.
    let mut git = Command::new("git");
    git.stdin(Stdio::null())
        .args(["cat-file", "blob"])
        .arg(format!("{base}:{}", row.path));
    let blob = capture(&mut git, root, (*remaining).min(1024)).await?;
    *remaining -= blob.len();
    if blob.lines().nth(1) != Some(body.excerpt.as_str()) {
        return Err(UNSUPPORTED.into());
    }
    let value = literal(&blob, &side.identifier, row.path.ends_with(".py")).ok_or(UNSUPPORTED)?;
    Ok(Operand {
        identifier: side.identifier.clone(),
        value,
        evidence,
    })
}

pub(super) async fn compare(
    root: &Path,
    base: &str,
    rows: &[Row],
    sides: &[Side; 2],
    remaining: &mut usize,
) -> Result<Comparison> {
    if rows.iter().filter(|r| r.matched).count() != 2 {
        return Err(UNSUPPORTED.into());
    }
    let left = operand(root, base, rows, &sides[0], remaining).await?;
    let right = operand(root, base, rows, &sides[1], remaining).await?;
    let order = match left.value.cmp(&right.value) {
        Ordering::Less => "lt",
        Ordering::Equal => "eq",
        Ordering::Greater => "gt",
    };
    Ok(Comparison {
        operands: [left, right],
        order,
    })
}

#[cfg(test)]
mod tests {
    use super::literal;

    #[test]
    fn exact_decimal_returns_only() {
        for digits in ["0", "42", "9007199254740991"] {
            let value = digits.parse().unwrap();
            assert_eq!(
                literal(
                    &format!("def limit():\r\n    return {digits}\r\n"),
                    "limit",
                    true
                ),
                Some(value)
            );
            for prefix in ["", "async "] {
                let js = format!("export {prefix}function limit() {{\n\treturn {digits};\n}}");
                assert_eq!(literal(&js, "limit", false), Some(value));
                assert_eq!(literal(&js, "other", false), None);
                assert_eq!(
                    literal(&format!("{js}\nlimit = other"), "limit", false),
                    None
                );
            }
        }
        for expr in [
            "",
            "+1",
            "-1",
            "01",
            "1.0",
            "1e2",
            "0x2",
            "1_000",
            " 7",
            "7 ",
            "7 + 2",
            "7 # note",
            "7\\\n + 2",
            "9007199254740992",
            "18446744073709551616",
            "７",
        ] {
            assert_eq!(
                literal(&format!("def limit():\n    return {expr}"), "limit", true),
                None
            );
            assert_eq!(
                literal(
                    &format!("export function limit() {{\n  return {expr};\n}}"),
                    "limit",
                    false
                ),
                None
            );
        }
    }

    #[test]
    fn reject_uncertain_context() {
        let source = "def limit():\n    return 7\n";
        for prefix in ["@wrapper\n", "'''\n", "# comment\n", "\n", " "] {
            assert_eq!(literal(&format!("{prefix}{source}"), "limit", true), None);
        }
        for suffix in ["\n", "limit = other", "ｌｉｍｉｔ = other", "'''", "# note"] {
            assert_eq!(literal(&format!("{source}{suffix}"), "limit", true), None);
        }
        assert_eq!(literal("def limit():\nreturn 7", "limit", true), None);
        assert_eq!(
            literal("export function limit() {\n  return 7;", "limit", false),
            None
        );
    }
}
