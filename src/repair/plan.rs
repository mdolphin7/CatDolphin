//! The caller supplies the entire authorization. Never open a plan from the checkout.
use super::{Repair, Result, workspace::valid_path};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{collections::HashSet, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    root: String,
    base: String,
    tasks: Vec<Box<RawValue>>,
    integration: Option<Box<RawValue>>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Integration {
    tasks: [String; 2],
    pub test: String,
    #[serde(default)]
    pub shared_modules: Vec<String>,
    #[serde(default)]
    pub private_modules: Vec<String>,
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
    #[serde(default)]
    holdout_modules: Vec<String>,
    #[serde(default)]
    shared_modules: Vec<String>,
}

// Both the repository root and src are on the isolated Python import path.
fn module_key(path: &str) -> String {
    let path = path
        .strip_suffix(".py")
        .unwrap_or(path)
        .to_ascii_lowercase();
    let path = path.strip_prefix("src/").unwrap_or(&path);
    path.strip_suffix("/__init__").unwrap_or(path).to_owned()
}

fn module_keys(paths: &[String]) -> Result<HashSet<String>> {
    let mut keys = HashSet::new();
    for path in paths {
        if !valid_path(path)
            || !path
                .strip_suffix(".py")
                .unwrap_or(path)
                .split('/')
                .all(crate::ask::identifier)
            || !keys.insert(module_key(path))
        {
            return Err("invalid or duplicate dependency".into());
        }
    }
    Ok(keys)
}

// Serde also accepts positional arrays for structs. Only allow named fields.
fn object<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    if !text.trim_start().starts_with('{') {
        return Err("expected a plan object".into());
    }
    Ok(serde_json::from_str(text).map_err(|_| "invalid repair plan")?)
}

struct Reviewed {
    base: String,
    tasks: Vec<Task>,
    integration: Option<Integration>,
}

fn read_plan(root: &Path) -> Result<Reviewed> {
    let plan: Plan = object(&crate::bounded_input(65536)?)?;
    if root.to_str() != Some(plan.root.as_str()) || !(1..=32).contains(&plan.tasks.len()) {
        return Err("wrong repository or invalid task count".into());
    }
    let mut tasks = Vec::new();
    let mut names = HashSet::new();
    let mut visible = HashSet::new();
    let mut private = HashSet::new();
    let mut modules = HashSet::new();
    let mut shared = HashSet::new();
    for raw in plan.tasks {
        let mut task: Task = object(raw.get())?;
        if !crate::ask::identifier(&task.name)
            || task.name.len() > 128
            || !crate::ask::identifier(&task.symbol)
            || task.symbol.len() > 256
            || task.goal.trim().is_empty()
            || task.goal.len() > 4096
            || !valid_path(&task.file)
            || !valid_path(&task.test)
            || !valid_path(&task.holdout)
            || task.holdout_modules.len() + task.shared_modules.len() > 4
            || task.file.eq_ignore_ascii_case(&task.test)
        {
            return Err("invalid or duplicate task".into());
        }
        modules.extend(module_keys(&task.holdout_modules)?);
        shared.extend(module_keys(&task.shared_modules)?);
        visible.insert(task.file.to_ascii_lowercase());
        visible.insert(task.test.to_ascii_lowercase());
        private.insert(task.holdout.to_ascii_lowercase());
        if !names.insert(task.name.clone()) {
            return Err("invalid or duplicate task".into());
        }
        if plan.integration.is_some() {
            task.shared_modules.sort_unstable();
        }
        tasks.push(task);
    }
    if !modules.is_disjoint(&shared) {
        return Err("private module cannot be shared".into());
    }
    modules.extend(shared);
    if visible
        .iter()
        .chain(&private)
        .any(|p| modules.contains(&module_key(p)))
    {
        return Err("dependency overlaps another input".into());
    }
    if !private.is_disjoint(&visible) {
        return Err("holdout overlaps a visible input".into());
    }
    let mut integration = plan
        .integration
        .map(|raw| object::<Integration>(raw.get()))
        .transpose()?;
    if let Some(pair) = &mut integration {
        let [a, b] = pair
            .tasks
            .each_ref()
            .map(|name| tasks.iter().find(|t| &t.name == name));
        let (Some(a), Some(b)) = (a, b) else {
            return Err("unknown integration task".into());
        };
        if pair.shared_modules.len() + pair.private_modules.len() > 4 {
            return Err("too many integration dependencies".into());
        }
        pair.shared_modules.sort_unstable();
        if pair.shared_modules != a.shared_modules || pair.shared_modules != b.shared_modules {
            return Err("integration and both tasks require identical shared paths".into());
        }
        let mut exclusive = module_keys(&pair.private_modules)?;
        if !exclusive.insert(module_key(&pair.test))
            || !exclusive.is_disjoint(&modules)
            || visible
                .iter()
                .chain(&private)
                .any(|path| exclusive.contains(&module_key(path)))
        {
            return Err("invalid or overlapping integration input".into());
        }
        // Require distinct import identities across both source and individual test sets.
        let paths = [a, b]
            .into_iter()
            .flat_map(|t| [&t.file, &t.test, &t.holdout])
            .chain(std::iter::once(&pair.test))
            .cloned()
            .collect::<Vec<_>>();
        module_keys(&paths)?;
    }
    Ok(Reviewed {
        base: plan.base,
        tasks,
        integration,
    })
}

pub(crate) fn list_tasks(repo: &Path, locate: Option<&str>) -> Result<()> {
    let root = repo.canonicalize()?;
    let plan = read_plan(&root)?;
    let integration = plan.integration.map(|p| p.tasks);
    if let Some(name) = locate {
        if integration
            .as_ref()
            .is_some_and(|pair| !pair.iter().any(|n| n == name))
        {
            return Err("task outside the integration pair".into());
        }
        let task = plan
            .tasks
            .iter()
            .find(|t| t.name == name)
            .ok_or("task not approved")?;
        let candidate =
            crate::ask::preview_pair(&root, &plan.base, &task.symbol, &task.file, &task.test)?;
        return crate::publish_json(&serde_json::json!({
            "base": plan.base, "name": name, "symbol": task.symbol,
            "candidate": candidate, "integration": integration,
        }));
    }
    let tasks: Vec<_> = plan
        .tasks
        .iter()
        .map(|t| serde_json::json!({"name": t.name, "symbol": t.symbol}))
        .collect();
    if !crate::ask::still_current(&root, &plan.base)? {
        return Err("task listing interrupted".into());
    }
    crate::publish_json(&serde_json::json!({
        "base": plan.base,
        "tasks": tasks,
        "integration": integration,
    }))
}

pub(super) fn select(spec: &Repair) -> Result<Vec<(String, Repair)>> {
    if spec.also.len() > 7 {
        return Err("select at most eight tasks".into());
    }
    let root = spec.repo.canonicalize()?;
    let mut plan = read_plan(&root)?;
    let mut selected = Vec::new();
    for name in std::iter::once(&spec.goal).chain(&spec.also) {
        // Removing a selected name rejects repeats before any execution.
        let index = plan
            .tasks
            .iter()
            .position(|t| &t.name == name)
            .ok_or("task not approved or repeated")?;
        let task = plan.tasks.swap_remove(index);
        let repair = Repair {
            repo: root.clone(),
            expect_head: Some(plan.base.clone()),
            file: Some(task.file),
            test: Some(task.test),
            holdout: Some(task.holdout),
            holdout_modules: task.holdout_modules,
            shared_modules: task.shared_modules,
            goal: task.goal,
            symbol: Some(task.symbol),
            also: Vec::new(),
            ..spec.clone()
        };
        selected.push((task.name, repair));
    }
    if let Some(pair) = plan.integration {
        let [(left, a), (right, _)] = selected.as_mut_slice() else {
            return Err("integration requires two selected tasks".into());
        };
        let [x, y] = &pair.tasks;
        if !spec.verify_pair || !((left == x && right == y) || (left == y && right == x)) {
            return Err("integration requires --verify-pair and the approved task names".into());
        }
        a.integration = Some(pair);
    }
    Ok(selected)
}
