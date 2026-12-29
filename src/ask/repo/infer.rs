//! Bounded lexical discovery. Only the selected literal goes to normal search.
use super::{Command, Path, Result, Stdio, capture};

const AMBIGUOUS: &str = "cannot infer a unique Python name, supply --focus";
const STOP: &str =
    "how does are is the do for a an in of to at where what why when after before and or with from";

fn definition(line: &str) -> Option<&str> {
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

fn choose<'a>(definitions: &'a str, question: &str) -> Option<&'a str> {
    let tokens: Vec<_> = question
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
        .collect();
    if !(2..=32).contains(&tokens.len()) {
        return None;
    }
    let mut matches = definitions.lines().filter_map(definition).filter(|name| {
        let mut parts = name.split('_');
        let first = parts.next().unwrap_or_default();
        parts.any(|part| part != first)
            && name.split('_').all(|part| {
                part.starts_with(|c: char| c.is_ascii_lowercase())
                    && tokens.contains(&part)
                    && !STOP.split_whitespace().any(|stop| stop == part)
            })
    });
    let name = matches.next()?;
    let parts: Vec<_> = name.split('_').collect();
    (matches.next().is_none() && tokens.windows(parts.len()).any(|w| w == parts)).then_some(name)
}

pub(super) async fn select(
    root: &Path,
    base: &str,
    question: &str,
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
        "-e",
        "^(async[[:blank:]]+)?def[[:blank:]]+",
        base,
        "--",
        "*.py",
        ":(exclude,glob)**/.*",
        ":(exclude,glob)**/.*/**",
    ]);
    let definitions = capture(&mut git, root, *remaining / 2)
        .await
        .map_err(|_| AMBIGUOUS)?;
    *remaining -= definitions.len();
    Ok(choose(&definitions, &question.to_ascii_lowercase())
        .ok_or(AMBIGUOUS)?
        .to_owned())
}

#[cfg(test)]
mod tests {
    use super::choose;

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
