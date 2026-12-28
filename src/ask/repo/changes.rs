//! Read raw object IDs and compare pinned blobs. No path from the tree becomes an argument.
use super::{Command, Duration, Path, Result, SEARCH_BYTES, SOURCE_PATHS, Stdio, head, json};
use crate::process::capture_bytes;
use serde_json::Value;

fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// Conservative naming filter for synthetic projects. It cannot classify file contents.
fn eligible(path: &str) -> bool {
    const PRIVATE: &[&str] = &[
        "test",
        "tests",
        "spec",
        "specs",
        "check",
        "checks",
        "independent",
        "holdout",
        "private",
        "hidden",
        "secret",
        "secrets",
    ];
    path.len() <= 240
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./ ".contains(&b))
        && path.split('/').all(|part| {
            let stem = part.split('.').next().unwrap_or_default();
            !stem.is_empty()
                && !stem.ends_with("Test")
                && !stem.ends_with("Tests")
                && !part
                    .to_ascii_lowercase()
                    .split(['.', '-', '_', ' '])
                    .any(|word| PRIVATE.contains(&word))
        })
}

async fn git(root: &Path, args: &[&str], budget: &mut usize) -> Result<Vec<u8>> {
    let mut cmd = Command::new("git");
    cmd.stdin(Stdio::null())
        .args(["--no-pager", "-c", "core.fsmonitor=false"])
        .args(args);
    let data = capture_bytes(&mut cmd, root, *budget).await?;
    *budget -= data.len();
    Ok(data)
}

async fn blob(root: &Path, id: &str, budget: &mut usize) -> Result<Option<String>> {
    if id.bytes().all(|b| b == b'0') {
        return Ok(Some(String::new()));
    }
    let data = git(root, &["cat-file", "blob", id], budget).await?;
    Ok(String::from_utf8(data).ok().filter(|text| {
        !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    }))
}

// Bound both axes before allocating the longest-common-subsequence table.
fn compare(before: &str, after: &str) -> Result<(Vec<Value>, Vec<Value>)> {
    let a: Vec<_> = before.split_inclusive('\n').collect();
    let b: Vec<_> = after.split_inclusive('\n').collect();
    if a.len() > 512 || b.len() > 512 {
        return Err("change preview supports up to 512 lines per blob".into());
    }
    let mut lengths = vec![vec![0u16; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lengths[i][j] = if a[i] == b[j] {
                1 + lengths[i + 1][j + 1]
            } else {
                lengths[i + 1][j].max(lengths[i][j + 1])
            };
        }
    }
    let mut removed = vec![true; a.len()];
    let mut added = vec![true; b.len()];
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            removed[i] = false;
            added[j] = false;
            i += 1;
            j += 1;
        } else if lengths[i + 1][j] >= lengths[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    Ok((context(&a, &removed)?, context(&b, &added)?))
}

fn context(lines: &[&str], changed: &[bool]) -> Result<Vec<Value>> {
    let mut rows = vec![];
    for (i, line) in lines.iter().enumerate() {
        if !changed[i.saturating_sub(1)..(i + 2).min(lines.len())].contains(&true) {
            continue;
        }
        if line.len() > 480 {
            return Err("change preview line too long".into());
        }
        rows.push(json!({"line":i+1,"changed":changed[i],"text":line}));
    }
    Ok(rows)
}

async fn preview(root: &Path, base: &str) -> Result<Value> {
    let tip = head(root).await?;
    if !oid(base) || !oid(&tip) || base.len() != tip.len() {
        return Err("expected full lowercase base commit ID".into());
    }
    let mut budget = SEARCH_BYTES;
    let resolved = git(
        root,
        &["rev-parse", "--verify", &format!("{base}^{{commit}}")],
        &mut budget,
    )
    .await?;
    if resolved.strip_suffix(b"\n") != Some(base.as_bytes()) {
        return Err("expected a commit object".into());
    }
    let mut args = vec![
        "diff-tree",
        "--no-commit-id",
        "--raw",
        "-r",
        "-z",
        "--no-abbrev",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=all",
        base,
        &tip,
        "--",
    ];
    args.extend_from_slice(SOURCE_PATHS);
    let raw = git(root, &args, &mut budget).await?;
    let mut fields = raw
        .split_inclusive(|b| *b == 0)
        .map(|part| part.strip_suffix(&[0]).ok_or("unterminated change record"));
    let mut files = vec![];
    let mut omitted = 0;
    let mut remaining = 16;
    while let Some(header) = fields.next() {
        let path = fields.next().ok_or("missing change path")??;
        let parts: Vec<_> = std::str::from_utf8(header?)?
            .strip_prefix(':')
            .ok_or("bad change header")?
            .split(' ')
            .collect();
        let [old, new, left, right, kind] = parts[..] else {
            return Err("bad change record".into());
        };
        if !oid(left) || !oid(right) {
            return Err("invalid blob ID".into());
        }
        let path = std::str::from_utf8(path).unwrap_or_default();
        if !eligible(path)
            || ![old, new]
                .iter()
                .all(|m| matches!(*m, "000000" | "100644" | "100755"))
            || !matches!(kind, "A" | "D" | "M")
            || left == right
        {
            omitted += 1;
            continue;
        }
        if remaining == 0 {
            return Err("too many changed files".into());
        }
        remaining -= 1;
        let (Some(before), Some(after)) = (
            blob(root, left, &mut budget).await?,
            blob(root, right, &mut budget).await?,
        ) else {
            omitted += 1;
            continue;
        };
        let (removed, added) = compare(&before, &after)?;
        files.push(json!({"path":path,"kind":kind,"before":removed,"after":added}));
    }
    Ok(json!({"base":base,"head":tip,"files":files,"omitted":omitted}))
}

pub(crate) fn changes(root: &Path, base: &str) -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let report = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), preview(root, base)).await
    })??;
    let mut data = serde_json::to_vec(&report)?;
    data.push(b'\n');
    if data.len() > SEARCH_BYTES {
        return Err("change preview too large".into());
    }
    crate::output::publish(data, ())?;
    Ok(())
}
