//! The caller supplies the entire authorization. Never open a plan from the checkout.
use super::{Repair, Result, workspace::valid_path};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    root: String,
    base: String,
    tasks: Vec<Box<RawValue>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    name: String,
    symbol: String,
    goal: String,
    file: String,
    test: String,
    holdout: String,
}

// Serde also accepts positional arrays for structs. Only allow named fields.
fn object<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    if !text.trim_start().starts_with('{') {
        return Err("expected a plan object".into());
    }
    Ok(serde_json::from_str(text).map_err(|_| "invalid repair plan")?)
}

pub(super) fn apply(spec: &mut Repair, text: &str) -> Result<()> {
    let plan: Plan = object(text)?;
    let root = spec.repo.canonicalize()?;
    if root.to_str() != Some(plan.root.as_str()) || !(1..=32).contains(&plan.tasks.len()) {
        return Err("wrong repository or invalid task count".into());
    }
    let mut names = HashSet::new();
    let mut visible = HashSet::new();
    let mut private = HashSet::new();
    let mut chosen = None;
    for raw in plan.tasks {
        let task: Task = object(raw.get())?;
        if !crate::ask::identifier(&task.name)
            || task.name.len() > 128
            || !names.insert(task.name.clone())
            || !crate::ask::identifier(&task.symbol)
            || task.symbol.len() > 256
            || task.goal.trim().is_empty()
            || task.goal.len() > 4096
            || !valid_path(&task.file)
            || !valid_path(&task.test)
            || !valid_path(&task.holdout)
            || task.file.eq_ignore_ascii_case(&task.test)
        {
            return Err("invalid or duplicate task".into());
        }
        visible.insert(task.file.to_ascii_lowercase());
        visible.insert(task.test.to_ascii_lowercase());
        private.insert(task.holdout.to_ascii_lowercase());
        if task.name == spec.goal {
            chosen = Some(task);
        }
    }
    if !private.is_disjoint(&visible) {
        return Err("holdout overlaps a visible input".into());
    }
    let task = chosen.ok_or("task not approved")?;
    spec.repo = root;
    spec.expect_head = Some(plan.base);
    spec.file = Some(task.file);
    spec.test = Some(task.test);
    spec.holdout = Some(task.holdout);
    spec.goal = task.goal;
    spec.symbol = Some(task.symbol);
    Ok(())
}
