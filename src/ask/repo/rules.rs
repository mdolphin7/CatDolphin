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

async fn evaluate(root: &Path, expected: &str, rules: &[Rule]) -> Result<serde_json::Value> {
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
    let rows = grep_at(root, super::Pattern::Rules(&names), &base, &mut remaining).await?;
    let mut modules = BTreeMap::new();
    let mut settings = BTreeMap::new();
    for name in names {
        let mut hits = rows.iter().filter(|r| whole_match(&r.excerpt, name));
        let mut setting = None;
        if let Some(row) = hits.next()
            && hits.next().is_none()
        {
            let path = row.path.as_str();
            let module = match modules.entry(path) {
                Entry::Occupied(slot) => slot.into_mut(),
                Entry::Vacant(slot) => {
                    let blob = integers::read_blob(root, &base, path, &mut remaining).await?;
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
    let report = summarize(&base, rules, &settings);
    if head(root).await? != expected {
        return Err("HEAD changed during review".into());
    }
    Ok(report)
}

fn summarize(
    base: &str,
    rules: &[Rule],
    settings: &BTreeMap<&str, Option<Setting>>,
) -> serde_json::Value {
    let mut satisfied = 0;
    let mut violated = 0;
    let mut results = Vec::new();
    for rule in rules {
        let status = match (
            &settings[rule.left.as_str()],
            &settings[rule.right.as_str()],
        ) {
            (Some(a), Some(b)) => {
                let ok = match rule.relation {
                    Relation::Lt => a.value < b.value,
                    Relation::Le => a.value <= b.value,
                    Relation::Eq => a.value == b.value,
                };
                if ok {
                    satisfied += 1;
                    "satisfied"
                } else {
                    violated += 1;
                    "violated"
                }
            }
            _ => "unknown",
        };
        results.push(serde_json::json!({"rule":rule,"status":status}));
    }
    let unknown = rules.len() - satisfied - violated;
    serde_json::json!({"base":base,"settings":settings,"results":results,
        "satisfied":satisfied,"violated":violated,"unknown":unknown,"passed":satisfied==rules.len()})
}

pub(crate) fn check_constants(root: &Path, expected: &str, rules: &[Rule]) -> Result<()> {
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
            checked = tokio::time::timeout(Duration::from_secs(10), evaluate(root, expected, rules)) => checked?,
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
