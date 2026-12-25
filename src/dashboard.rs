use catdolphin::{Dashboard, Ledger};
use std::{collections::HashMap, fmt::Write, path::Path, time::Duration};

pub fn show(
    ledger: &Ledger,
    project: &Path,
    frames: u8,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    for i in 0..frames {
        if i > 0 {
            std::thread::sleep(Duration::from_secs(1));
        }
        let frame = ledger.dashboard(project)?;
        let text = if json {
            serde_json::to_string(&frame)?
        } else {
            render(&frame)?
        };
        crate::output::publish(format!("{text}\n").into_bytes(), ())?;
    }
    Ok(())
}

fn render(frame: &Dashboard) -> Result<String, Box<dyn std::error::Error>> {
    let s = &frame.ledger;
    let mut out = format!(
        "Ledger · {} active ({} children) · {} runs without usage\n",
        s.active, s.active_children, s.runs_without_usage
    );
    let t = &s.totals;
    if t.calls == 0 {
        writeln!(out, "Tokens unknown")?;
    } else {
        writeln!(
            out,
            "Reported tokens · {} input ({} cached) + {} output · unpriced calls {}",
            t.input, t.cached, t.output, t.unpriced_calls
        )?;
    }
    writeln!(
        out,
        "Calls with missing usage · {} ({} invalid)",
        t.unreported_calls, t.invalid_calls
    )?;
    let mut children = HashMap::new();
    for run in s.runs.iter().rev() {
        children
            .entry(run.parent)
            .or_insert_with(Vec::new)
            .push(run);
    }
    let mut stack: Vec<_> = children
        .remove(&None)
        .unwrap_or_default()
        .into_iter()
        .map(|r| (r, 0usize))
        .collect();
    let mut seen = 0;
    while let Some((run, depth)) = stack.pop() {
        seen += 1;
        let indent = "  ".repeat(depth.min(12));
        let parent = run.parent.map(|p| format!(" ← #{p}")).unwrap_or_default();
        let u = &run.usage;
        let tokens = if u.calls == 0 {
            "unknown".to_owned()
        } else {
            format!("{} in / {} out", u.input, u.output)
        };
        writeln!(
            out,
            "{indent}#{}{parent} · {} · {} · [{tokens}]",
            run.id,
            run.state.escape_debug(),
            run.label.escape_debug()
        )?;
        if let Some(group) = children.remove(&Some(run.id)) {
            stack.extend(group.into_iter().map(|r| (r, depth + 1)));
        }
    }
    if seen != s.runs.len() {
        return Err("incomplete run tree".into());
    }
    writeln!(
        out,
        "Project reviews · {} shown",
        frame.project_reviews.len()
    )?;
    for item in &frame.project_reviews {
        writeln!(
            out,
            "  {} · attempt {} · queue sequence {}",
            item.event_id.escape_debug(),
            item.attempt,
            item.seq
        )?;
    }
    if frame.more_reviews
        && let Some(last) = frame.project_reviews.last()
    {
        writeln!(
            out,
            "More reviews · reuse the same ledger and project\ncatd --db DB queue --project PROJECT reviews --after {}",
            last.seq
        )?;
    }
    Ok(out)
}
