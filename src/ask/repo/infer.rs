//! Bounded lexical discovery. Only the selected literal goes to normal search.
use super::{Command, Language, Path, Result, Row, Stdio, capture};

// Include other bindings and Python definitions as ambiguity signals only.
const JS_PREFIX: &str = concat!(
    "^[[:blank:]]*(export[[:blank:]]+(default[[:blank:]]+)?)?",
    "(declare[[:blank:]]+)?(async[[:blank:]]+)?",
    "((function|def|const|let|var|class)[[:blank:]]+|function[[:blank:]]*[*][[:blank:]]*)",
    "[a-zA-Z_$][a-zA-Z0-9_$]*[[:blank:]]*[(<]?"
);
const STOP: &str =
    "how does are is the do for a an in of to at where what why when after before and or with from";

pub(super) fn definition(line: &str) -> Option<&str> {
    let (header, _) = line.split_once('(')?;
    let mut fields = header.split_ascii_whitespace();
    let mut keyword = fields.next()?;
    if keyword == "async" {
        keyword = fields.next()?;
    }
    let name = fields.next()?;
    (keyword == "def" && fields.next().is_none() && name.len() <= 256 && super::identifier(name))
        .then_some(name)
}

fn js_header(line: &str) -> Option<(&str, bool)> {
    let header = line.split(['(', '<']).next()?;
    // Generator declarations compete for the name but cannot be selected.
    if let Some((_, name)) = header.split_once('*') {
        return Some((name.trim(), false));
    }
    let mut fields = header.split_ascii_whitespace();
    let keyword = fields.find(|w| !matches!(*w, "export" | "default" | "async" | "declare"))?;
    let name = fields.next()?;
    let callable = keyword == "function" && fields.next().is_none() && header.len() < line.len();
    Some((name, callable))
}

pub(super) fn js_definition(row: &Row, term: &str) -> bool {
    [".js", ".ts", ".tsx"]
        .iter()
        .any(|ext| row.path.ends_with(ext))
        && js_header(&row.excerpt) == Some((term, true))
}

fn choose<'a>(definitions: &'a str, question: &str, language: Language) -> Option<&'a str> {
    let tokens: Vec<_> = question
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
        .collect();
    if !(2..=32).contains(&tokens.len()) {
        return None;
    }
    let mut selected = None;
    for (name, callable) in definitions.lines().filter_map(|line| match language {
        Language::Python => definition(line).map(|n| (n, true)),
        Language::Js => {
            js_header(line).map(|(name, function)| (name, function && !name.contains(['_', '$'])))
        }
    }) {
        if name.len() > 256 || !name.starts_with(|c: char| c.is_ascii_lowercase()) {
            continue;
        }
        let mut snake = String::new();
        let words = match language {
            Language::Python => name,
            Language::Js => {
                for c in name.chars() {
                    if c.is_ascii_uppercase() {
                        snake.push('_');
                    }
                    snake.push(c.to_ascii_lowercase());
                }
                &snake
            }
        };
        let parts: Vec<_> = words.split('_').collect();
        if parts.iter().all(|p| *p == parts[0])
            || !parts.iter().all(|part| {
                part.starts_with(|c: char| c.is_ascii_lowercase())
                    && tokens.contains(part)
                    && !STOP.split_whitespace().any(|stop| stop == *part)
            })
        {
            continue;
        }
        if !callable || selected.is_some() || !tokens.windows(parts.len()).any(|w| w == parts) {
            return None;
        }
        selected = Some(name);
    }
    selected
}

#[derive(Clone, Copy, Debug, thiserror::Error)]
#[error("cannot infer a unique {0} name, supply --focus")]
pub(super) struct NoFocus(&'static str);

pub(super) async fn select(
    root: &Path,
    base: &str,
    question: &str,
    language: Language,
    remaining: &mut usize,
) -> Result<String> {
    let mut git = Command::new("git");
    git.stdin(Stdio::null()).args([
        "--no-pager",
        "grep",
        "--no-color",
        "--no-column",
        "--no-line-number",
        "--no-textconv",
        "-I",
        "-h",
        "-E",
    ]);
    let error = match language {
        Language::Python => {
            git.args([
                "-e",
                "^(async[[:blank:]]+)?def[[:blank:]]+",
                base,
                "--",
                "*.py",
            ]);
            NoFocus("Python")
        }
        Language::Js => {
            git.args([
                "-o", "-e", JS_PREFIX, base, "--", "*.js", "*.ts", "*.tsx", "*.py",
            ]);
            NoFocus("JS or TS")
        }
    };
    git.args([":(exclude,glob)**/.*", ":(exclude,glob)**/.*/**"]);
    let definitions = capture(&mut git, root, *remaining / 2)
        .await
        .map_err(|_| error)?;
    *remaining -= definitions.len();
    Ok(
        choose(&definitions, &question.to_ascii_lowercase(), language)
            .ok_or(error)?
            .to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::Language;

    fn choose<'a>(definitions: &'a str, question: &str) -> Option<&'a str> {
        super::choose(definitions, question, Language::Python)
    }

    #[test]
    fn js_needs_one_callable_with_ordered_words() {
        let header = "export default async function itemSize<";
        let select =
            |lines: &str| super::choose(lines, "item size", Language::Js).map(str::to_owned);
        assert_eq!(select(header).as_deref(), Some("itemSize"));
        for other in [
            "async function *itemSize(",
            "function*itemSize(",
            "function sizeItem(",
            "def item_size(",
            "const itemSize",
            "function itemSize (",
        ] {
            assert_eq!(select(&format!("{header}\n{other}")), None);
        }
        for unsupported in [
            "const itemSize",
            "function item_size(",
            "async function *itemSize(",
            "function*itemSize(",
            "function sizeItem(",
            "function itemSize",
            "function ItemSize(",
        ] {
            assert_eq!(select(unsupported), None);
        }
    }

    #[test]
    fn only_one_ordered_phrase_can_win() {
        let defs = "def queue_size(x):\nasync def parcel_weight (x):";
        assert_eq!(choose(defs, "how is parcel weight?"), Some("parcel_weight"));
        for question in [
            "queue",
            "size queue",
            "queue and size",
            "queue size or parcel weight",
        ] {
            assert_eq!(choose(defs, question), None);
        }
        for other in [
            "def queue_size (x):",
            "async def size_queue(x):",
            "def pending_queue_size(x):",
        ] {
            assert_eq!(
                choose(&format!("{defs}\n{other}"), "pending queue size"),
                None
            );
        }
    }

    #[test]
    fn reject_weak_or_malformed_matches() {
        for line in [
            "def why_is(x):",
            "def item_item(x):",
            "def item__size(x):",
            "def item_size broken(x):",
            "def item_size:",
            "def 9_item(x):",
        ] {
            assert_eq!(choose(line, "why is item item size"), None);
        }
    }
}
