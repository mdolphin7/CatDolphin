//! Compare two displayed integer literals. Never evaluate source expressions.
use super::{Command, Path, Result, Row, Serialize, Side, Stdio, capture};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, btree_map::Entry},
};

#[derive(Clone, Copy, clap::ValueEnum)]
pub(crate) enum IntegerMode {
    Getters,
    Constants,
}

const INVALID_MODULE: &str = "expected two unique integers in simple constant modules";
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

pub(super) fn allowed(name: &str, python: bool) -> bool {
    // In addition to ASCII identifier syntax, module bindings have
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
    super::identifier(name) && !forbidden.split_ascii_whitespace().any(|word| word == name)
}

pub(super) fn decimal(digits: &str) -> Option<u64> {
    let value = digits.parse::<u64>().ok()?;
    (digits == value.to_string() && value < (1 << 53)).then_some(value)
}

fn literal(blob: &str, name: &str, python: bool) -> Option<u64> {
    if !allowed(name, python) {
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
    if lines.next().is_some() {
        return None;
    }
    decimal(digits)
}

pub(super) async fn read_blob(
    root: &Path,
    base: &str,
    path: &str,
    remaining: &mut usize,
) -> Result<String> {
    // Grep context alone cannot rule out a distant suffix or rebinding.
    let mut git = Command::new("git");
    git.stdin(Stdio::null())
        .args(["cat-file", "blob"])
        .arg(format!("{base}:{path}"));
    let blob = capture(&mut git, root, (*remaining).min(1024)).await?;
    *remaining -= blob.len();
    Ok(blob)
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
    let blob = read_blob(root, base, &row.path, remaining).await?;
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

pub(super) fn bindings(blob: &str, path: &str) -> Option<BTreeMap<String, (usize, u64)>> {
    let python = path.ends_with(".py");
    if !python && ![".js", ".ts", ".tsx"].iter().any(|ext| path.ends_with(ext)) {
        return None;
    }
    let mut values = BTreeMap::new();
    for (index, line) in blob.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let assignment = if python {
            line
        } else {
            line.strip_prefix("export const ")?.strip_suffix(';')?
        };
        let (name, digits) = assignment.split_once(" = ")?;
        if !allowed(name, python)
            || (python
                && (!name.starts_with(|c: char| c.is_ascii_uppercase())
                    || name.bytes().any(|b| b.is_ascii_lowercase())))
        {
            return None;
        }
        if values
            .insert(name.to_owned(), (index + 1, decimal(digits)?))
            .is_some()
        {
            return None;
        }
    }
    Some(values)
}

async fn constants(
    root: &Path,
    base: &str,
    rows: &[Row],
    sides: &[Side; 2],
    remaining: &mut usize,
) -> Result<[Operand; 2]> {
    let mut modules = BTreeMap::new();
    for side in sides {
        let &[index] = side.evidence.as_slice() else {
            return Err(INVALID_MODULE.into());
        };
        let path = rows[index - 1].path.as_str();
        if let Entry::Vacant(slot) = modules.entry(path) {
            let blob = read_blob(root, base, path, remaining).await?;
            slot.insert(bindings(&blob, path).ok_or(INVALID_MODULE)?);
        }
    }
    let resolve = |side: &Side| -> Result<Operand> {
        let evidence = side.evidence[0];
        let row = &rows[evidence - 1];
        let &(line, value) = modules[row.path.as_str()]
            .get(&side.identifier)
            .ok_or(INVALID_MODULE)?;
        if row.line != line {
            return Err(INVALID_MODULE.into());
        }
        Ok(Operand {
            identifier: side.identifier.clone(),
            value,
            evidence,
        })
    };
    Ok([resolve(&sides[0])?, resolve(&sides[1])?])
}

pub(super) async fn compare(
    root: &Path,
    base: &str,
    rows: &[Row],
    sides: &[Side; 2],
    remaining: &mut usize,
    mode: IntegerMode,
) -> Result<Comparison> {
    if rows.iter().filter(|r| r.matched).count() != 2 {
        return Err(match mode {
            IntegerMode::Getters => UNSUPPORTED,
            IntegerMode::Constants => INVALID_MODULE,
        }
        .into());
    }
    let [left, right] = match mode {
        IntegerMode::Getters => [
            operand(root, base, rows, &sides[0], remaining).await?,
            operand(root, base, rows, &sides[1], remaining).await?,
        ],
        IntegerMode::Constants => constants(root, base, rows, sides, remaining).await?,
    };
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
    use super::{bindings, literal};

    #[test]
    fn constant_modules_preserve_line_numbers_and_validate_every_binding() {
        let py = bindings(
            "\r\nLIMIT_2 = 0\r\n\r\nCAP = 9007199254740991\r\n",
            "limits.py",
        )
        .unwrap();
        assert_eq!(py["LIMIT_2"], (2, 0));
        assert_eq!(py["CAP"], (4, 9007199254740991));
        for path in ["a.js", "b.ts", "c.tsx"] {
            let js = bindings("export const cap = 1;\nexport const max_2 = 99;", path).unwrap();
            assert_eq!(js["max_2"], (2, 99));
        }
        assert!(bindings("export const n = 1;", "other.rs").is_none());
        for line in [
            "A = 2",
            "_A = 1",
            "a = 2",
            "B = 1 # x",
            "Ａ = 2",
            "B = 1 + 1",
            "B = 01",
            "B = -3",
            "B = 9007199254740992",
            "B = '2'",
            "B = 2\\\n + 1",
        ] {
            assert!(
                bindings(&format!("A = 1\n{line}"), "a.py").is_none(),
                "{line}"
            );
        }
        for line in [
            "export const a = 2;",
            "export const a = 1; // note",
            "export const await = 1;",
            "export const eval = 1;",
            "export let b = 2;",
            "export const b = 1.0;",
            "export const b = 2",
            "/*",
            "export const 1a = 0;",
        ] {
            assert!(
                bindings(&format!("export const a = 1;\n{line}"), "a.js").is_none(),
                "{line}"
            );
        }
    }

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
