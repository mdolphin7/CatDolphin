//! Explicit, read-only constraints over committed integer settings.
use super::{
    Duration, Path, Result, SEARCH_BYTES, Serialize, grep_at, head, identifier, integers,
    whole_match,
};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    str::FromStr,
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Relation {
    Lt,
    Le,
    Eq,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Rule {
    left: String,
    relation: Relation,
    right: String,
}

impl FromStr for Rule {
    type Err = &'static str;
    fn from_str(text: &str) -> std::result::Result<Self, Self::Err> {
        let invalid = "expected two distinct ASCII identifiers and lt, le or eq";
        let (left, rest) = text.split_once(':').ok_or(invalid)?;
        let (op, right) = rest.split_once(':').ok_or(invalid)?;
        if left == right
            || [left, right]
                .iter()
                .any(|s| s.len() > 256 || !identifier(s))
        {
            return Err(invalid);
        }
        let relation = match op {
            "lt" => Relation::Lt,
            "le" => Relation::Le,
            "eq" => Relation::Eq,
            _ => return Err(invalid),
        };
        Ok(Self {
            left: left.into(),
            relation,
            right: right.into(),
        })
    }
}

#[derive(Serialize)]
struct Setting {
    path: String,
    line: usize,
    value: u64,
}

type Settings<'a> = BTreeMap<&'a str, Option<Setting>>;

async fn snapshot<'a>(
    root: &Path,
    base: &str,
    names: &[&'a str],
    remaining: &mut usize,
) -> Result<Settings<'a>> {
    let rows = grep_at(root, super::Pattern::Rules(names), base, remaining).await?;
    let mut modules = BTreeMap::new();
    let mut settings = BTreeMap::new();
    for &name in names {
        let mut hits = rows.iter().filter(|r| whole_match(&r.excerpt, name));
        let mut setting = None;
        if let Some(row) = hits.next()
            && hits.next().is_none()
        {
            let path = row.path.as_str();
            let module = match modules.entry(path) {
                Entry::Occupied(slot) => slot.into_mut(),
                Entry::Vacant(slot) => {
                    let blob = integers::read_blob(root, base, path, remaining).await?;
                    slot.insert(integers::bindings(&blob, path))
                }
            };
            if let Some(&(line, value)) = module.as_ref().and_then(|m| m.get(name))
                && line == row.line
            {
                setting = Some(Setting {
                    path: path.into(),
                    line,
                    value,
                });
            }
        }
        settings.insert(name, setting);
    }
    Ok(settings)
}

async fn evaluate(
    root: &Path,
    expected: &str,
    since: Option<&str>,
    checkpoints: &[String],
    rules: &[Rule],
) -> Result<serde_json::Value> {
    let base = head(root).await?;
    if base != expected {
        return Err("HEAD differs from the reviewed commit".into());
    }
    let mut names: Vec<_> = rules
        .iter()
        .flat_map(|r| [r.left.as_str(), r.right.as_str()])
        .collect();
    names.sort_unstable();
    names.dedup();
    let mut remaining = SEARCH_BYTES;
    let mut commits: Vec<_> = since
        .into_iter()
        .chain(checkpoints.iter().map(String::as_str))
        .collect();
    for (i, &id) in commits.iter().enumerate() {
        if id == base || commits[..i].contains(&id) {
            return Err(if checkpoints.is_empty() {
                "expected two distinct commits"
            } else {
                "expected distinct commits"
            }
            .into());
        }
        super::changes::validate_base(root, id, &base, &mut remaining).await?;
    }
    commits.push(&base);
    let mut snapshots = Vec::new();
    for id in commits {
        snapshots.push((id, snapshot(root, id, &names, &mut remaining).await?));
    }
    let report = match snapshots.as_slice() {
        [(id, settings)] => summarize(id, rules, settings),
        [(old, before), (new, after)] => transitions(old, new, rules, before, after),
        _ => timeline(&snapshots, rules),
    };
    if head(root).await? != expected {
        return Err("HEAD changed during review".into());
    }
    Ok(report)
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Satisfied,
    Violated,
    Unknown,
}

impl Rule {
    fn status(&self, settings: &Settings<'_>) -> Status {
        let (Some(a), Some(b)) = (
            &settings[self.left.as_str()],
            &settings[self.right.as_str()],
        ) else {
            return Status::Unknown;
        };
        let ok = match self.relation {
            Relation::Lt => a.value < b.value,
            Relation::Le => a.value <= b.value,
            Relation::Eq => a.value == b.value,
        };
        if ok {
            Status::Satisfied
        } else {
            Status::Violated
        }
    }
}

fn transition(old: Status, new: Status) -> &'static str {
    use Status::*;
    match (old, new) {
        (Satisfied, Violated) => "introduced",
        (Violated, Satisfied) => "resolved",
        (Violated, Violated) => "persistent",
        (Satisfied, Satisfied) => "stable",
        (Unknown, _) | (_, Unknown) => "unknown",
    }
}

fn timeline(snapshots: &[(&str, Settings<'_>)], rules: &[Rule]) -> serde_json::Value {
    let mut passed = true;
    let mut head_passed = true;
    let mut results = Vec::new();
    for rule in rules {
        let statuses: Vec<_> = snapshots
            .iter()
            .map(|(_, settings)| rule.status(settings))
            .collect();
        let transitions: Vec<_> = statuses
            .windows(2)
            .map(|pair| transition(pair[0], pair[1]))
            .collect();
        passed &= statuses.iter().all(|s| *s == Status::Satisfied);
        head_passed &= statuses.last() == Some(&Status::Satisfied);
        results
            .push(serde_json::json!({"rule":rule, "statuses":statuses, "transitions":transitions}));
    }
    let samples: Vec<_> = snapshots
        .iter()
        .map(|(commit, settings)| serde_json::json!({"commit":commit,"settings":settings}))
        .collect();
    serde_json::json!({"samples":samples,"results":results,"passed":passed,"head_passed":head_passed})
}

fn transitions(
    base: &str,
    head: &str,
    rules: &[Rule],
    before: &Settings<'_>,
    after: &Settings<'_>,
) -> serde_json::Value {
    let mut counts = BTreeMap::from([
        ("introduced", 0),
        ("resolved", 0),
        ("persistent", 0),
        ("stable", 0),
        ("unknown", 0),
    ]);
    let mut results = Vec::new();
    for rule in rules {
        let old = rule.status(before);
        let new = rule.status(after);
        let transition = transition(old, new);
        *counts.entry(transition).or_default() += 1;
        results.push(
            serde_json::json!({"rule":rule, "before":old, "after":new, "transition":transition}),
        );
    }
    let changed: Vec<_> = before
        .iter()
        .filter_map(|(&name, old)| {
            let (a, b) = (old.as_ref()?, after[name].as_ref()?);
            (a.value != b.value).then_some(name)
        })
        .collect();
    let passed = counts["stable"] + counts["resolved"] == rules.len();
    serde_json::json!({"base":base,"head":head,"before":before,"after":after,
        "changed":changed,"results":results,"counts":counts,"passed":passed})
}

fn summarize(base: &str, rules: &[Rule], settings: &Settings<'_>) -> serde_json::Value {
    let mut satisfied = 0;
    let mut violated = 0;
    let mut results = Vec::new();
    for rule in rules {
        let status = rule.status(settings);
        match status {
            Status::Satisfied => satisfied += 1,
            Status::Violated => violated += 1,
            Status::Unknown => (),
        }
        results.push(serde_json::json!({"rule":rule,"status":status}));
    }
    let unknown = rules.len() - satisfied - violated;
    serde_json::json!({"base":base,"settings":settings,"results":results,
        "satisfied":satisfied,"violated":violated,"unknown":unknown,"passed":satisfied==rules.len()})
}

pub(crate) fn check_constants(
    root: &Path,
    expected: &str,
    since: Option<&str>,
    checkpoints: &[String],
    rules: &[Rule],
) -> Result<()> {
    if checkpoints.len() > 2 || (!checkpoints.is_empty() && since.is_none()) {
        return Err("use --since with at most two checkpoints".into());
    }
    if !(1..=8).contains(&rules.len()) {
        return Err("expected one to eight rules".into());
    }
    for (i, rule) in rules.iter().enumerate() {
        if rules[..i].iter().any(|r| {
            r == rule
                || (r.relation == Relation::Eq
                    && rule.relation == Relation::Eq
                    && r.left == rule.right
                    && r.right == rule.left)
        }) {
            return Err("duplicate rule".into());
        }
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let report = rt.block_on(async {
        tokio::select! {
            biased;
            _ = tokio::signal::ctrl_c() => Err("interrupted".into()),
            checked = tokio::time::timeout(Duration::from_secs(10), evaluate(root, expected, since, checkpoints, rules)) => checked?,
        }
    })?;
    crate::publish_json(&report)?;
    if report["passed"] != true {
        return Err("one or more rules violated or unknown".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_bounded_and_explicit() {
        for invalid in [
            "", "a:b", "a:eq:a", "a:lt:b:c", "a:+:b", "a:lt:1", "a:le:b.*", "a:eq:中",
        ] {
            assert!(invalid.parse::<Rule>().is_err());
        }
        assert!(format!("a:eq:{}", "x".repeat(257)).parse::<Rule>().is_err());
        assert!(format!("a:eq:{}", "x".repeat(256)).parse::<Rule>().is_ok());
    }

    #[test]
    fn a_violation_and_a_gap_both_block_success() {
        let value = |value| {
            Some(Setting {
                path: "test.py".into(),
                line: 1,
                value,
            })
        };
        let settings = BTreeMap::from([
            ("A", value(0)),
            ("B", value(1)),
            ("C", value(1)),
            ("D", None),
        ]);
        let rules =
            ["A:lt:B", "B:le:C", "C:eq:B", "B:lt:C", "D:eq:B"].map(|s| s.parse::<Rule>().unwrap());
        assert_eq!(summarize("test", &rules[..3], &settings)["passed"], true);
        assert_eq!(summarize("test", &rules[3..4], &settings)["passed"], false);
        assert_eq!(summarize("test", &rules[4..], &settings)["passed"], false);
        let report = summarize("test", &rules, &settings);
        assert_eq!(report["satisfied"], 3);
        assert_eq!(report["violated"], 1);
        assert_eq!(report["unknown"], 1);
        assert_eq!(report["results"][3]["status"], "violated");
        assert_eq!(report["results"][4]["status"], "unknown");
    }
}
