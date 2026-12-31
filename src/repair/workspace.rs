use super::{Edit, Repair, Result};
use crate::process::capture;
use serde::Deserialize;
use std::{
    fs,
    io::{Seek, Write},
    path::Path,
    process::Stdio,
    time::Duration,
};
use tokio::process::Command;

pub(super) const PATCH_CONTEXT: usize = 3;
const LIMIT: usize = 16384;
pub(super) struct Project<'a> {
    spec: &'a Repair,
    pub base: String,
    pub file: String,
    pub test: String,
    pub source: String,
    pub tests: String,
    modules: Vec<(String, String)>,
    pub candidate_checks: u32,
}

#[derive(Deserialize)]
pub(super) struct Check {
    #[serde(default)]
    pub rejected: bool,
    pub tests: u32,
    pub failures: u32,
    #[serde(default)]
    pub errors: u32,
    pub passed: bool,
    pub suite: String,
    #[serde(default)]
    pub failure: String,
    failed_line: Option<usize>,
    return_line: Option<usize>,
}

impl Check {
    pub fn diagnostic(&self, tests: &str) -> String {
        match self
            .failed_line
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| tests.lines().nth(i))
        {
            Some(line) => format!("{:.256} failed with {}", line.trim(), self.failure),
            None => self.failure.clone(),
        }
    }
}

pub(super) fn valid_path(name: &str) -> bool {
    name.len() <= 240
        && name.ends_with(".py")
        && name.split('/').all(|s| {
            !s.is_empty()
                && !s.starts_with('.')
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        })
}

async fn git(root: &Path, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("git");
    cmd.stdin(Stdio::null())
        .args(["--no-pager", "--literal-pathspecs"])
        .args(args);
    capture(&mut cmd, root, LIMIT).await
}

pub(super) async fn check_head(root: &Path, base: &str) -> Result<()> {
    if git(root, &["rev-parse", "--verify", "HEAD^{commit}"])
        .await?
        .trim()
        != base
    {
        return Err("HEAD changed during repair".into());
    }
    Ok(())
}

pub(super) async fn preflight(tasks: &[(String, Repair)]) -> Result<()> {
    let spec = &tasks[0].1;
    let pair = spec
        .integration
        .as_ref()
        .ok_or("missing integration plan")?;
    let base = spec.expect_head.as_deref().ok_or("missing plan revision")?;
    if !spec.repo.join(".git").exists() {
        return Err("expected a repository root".into());
    }
    check_head(&spec.repo, base).await?;
    // Resolve the bounded plan in one tree lookup. Git returns entries in tree order.
    let mut paths: std::collections::BTreeSet<_> = std::iter::once(&pair.test)
        .chain(&pair.shared_modules)
        .chain(&pair.private_modules)
        .map(String::as_str)
        .collect();
    for (_, task) in tasks {
        paths.insert(task.file.as_deref().ok_or("missing source")?);
        paths.insert(task.test.as_deref().ok_or("missing visible test")?);
        paths.insert(task.holdout.as_deref().ok_or("missing independent test")?);
        paths.extend(task.holdout_modules.iter().map(String::as_str));
    }
    let mut args = vec!["ls-tree", "--full-tree", "-z", base, "--"];
    args.extend(paths.iter().copied());
    let entries = git(&spec.repo, &args).await?;
    for entry in entries.split_inclusive('\0') {
        let (path, oid) = blob_entry(entry)?;
        if !paths.remove(path) {
            return Err("unexpected committed path".into());
        }
        let text = blob_text(&spec.repo, oid).await?;
        if tasks.iter().any(|(_, t)| t.file.as_deref() == Some(path)) {
            check_source(&text)?;
        }
    }
    if !paths.is_empty() {
        return Err("missing committed input".into());
    }
    for (_, task) in tasks {
        task.confirm_pair(base).await?;
    }
    check_head(&spec.repo, base).await
}

async fn read_blob(root: &Path, base: &str, path: &str) -> Result<String> {
    let entry = git(root, &["ls-tree", "--full-tree", "-z", base, "--", path]).await?;
    let (name, oid) = blob_entry(&entry)?;
    if name != path {
        return Err("expected one exact path".into());
    }
    blob_text(root, oid).await
}

fn blob_entry(entry: &str) -> Result<(&str, &str)> {
    let (header, name) = entry.split_once('\t').ok_or("file missing at HEAD")?;
    let oid = header
        .strip_prefix("100644 blob ")
        .ok_or("expected a non-executable regular file")?;
    Ok((name.strip_suffix('\0').ok_or("unterminated path")?, oid))
}

fn check_source(source: &str) -> Result<()> {
    if !source.ends_with('\n') || source.lines().count() > 300 {
        return Err("expected up to 300 LF-terminated source lines".into());
    }
    Ok(())
}

async fn blob_text(root: &Path, oid: &str) -> Result<String> {
    let text = git(root, &["cat-file", "blob", oid]).await?;
    if text.is_empty()
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err("expected LF text".into());
    }
    Ok(text)
}

// Python also accepts return(x), return-x and a bare return.
// The verifier checks the actual AST before importing the candidate.
pub(super) fn is_return(s: &str) -> bool {
    s.trim_start()
        .strip_prefix("return")
        .is_some_and(|tail| !tail.starts_with(|c: char| c == '_' || c.is_alphanumeric()))
}

// Sorted, zero-based replacements. Merge touching contexts without exporting gaps.
fn render_patch(path: &str, lines: &[&str], edits: &[(usize, &str)]) -> String {
    let mut patch = format!("--- a/{path}\n+++ b/{path}\n");
    for group in edits.chunk_by(|a, b| b.0 - a.0 <= 2 * PATCH_CONTEXT + 1) {
        let start = group[0].0.saturating_sub(PATCH_CONTEXT);
        let end = (group[group.len() - 1].0 + 1 + PATCH_CONTEXT).min(lines.len());
        let span = start..end;
        let n = span.start + 1;
        let count = span.len();
        patch.push_str(&format!("@@ -{n},{count} +{n},{count} @@\n"));
        for i in span {
            let old = lines[i];
            if let Some((_, new)) = group.iter().find(|(index, _)| *index == i) {
                patch.push_str(&format!("-{old}\n+{new}\n"));
            } else {
                patch.push_str(&format!(" {old}\n"));
            }
        }
    }
    patch
}

fn shadows(entry: &str, paths: &[String]) -> bool {
    let matches = |candidate: &str| paths.iter().any(|p| p.eq_ignore_ascii_case(candidate));
    let entry = entry.to_ascii_lowercase();
    let Some((base, ext)) = entry.rsplit_once('.') else {
        return false;
    };
    let (dir, file) = base.split_at(base.rfind('/').map_or(0, |i| i + 1));
    match ext {
        "py" => matches(&entry),
        "pyc" => {
            if matches(&format!("{base}.py")) {
                return true;
            }
            let Some(parent) = dir.strip_suffix("__pycache__/") else {
                return false;
            };
            (parent.is_empty() || parent.ends_with('/'))
                && file
                    .split_once('.')
                    .is_some_and(|(stem, _)| matches(&format!("{parent}{stem}.py")))
        }
        "so" | "pyd" => {
            let stem = match file.split_once('.') {
                Some((stem, tag))
                    if tag == "abi3" || tag.starts_with("cpython-") || tag.starts_with("cp3") =>
                {
                    stem
                }
                _ => file,
            };
            matches(&format!("{dir}{stem}.py"))
        }
        _ => false,
    }
}

impl<'a> Project<'a> {
    pub async fn load(spec: &'a Repair) -> Result<Self> {
        if !spec.repo.join(".git").exists() {
            return Err("--repo must name the root of a trusted Git checkout".into());
        }
        let base = git(&spec.repo, &["rev-parse", "--verify", "HEAD^{commit}"])
            .await?
            .trim()
            .to_owned();
        if spec
            .expect_head
            .as_ref()
            .is_some_and(|expected| expected != &base)
        {
            return Err("HEAD differs from the reviewed commit".into());
        }
        let (file, test) = match (&spec.file, &spec.test) {
            (Some(f), Some(t)) => (f.clone(), t.clone()),
            (None, None) => {
                let tree = git(
                    &spec.repo,
                    &[
                        "ls-tree",
                        "-r",
                        "-z",
                        "--name-only",
                        &base,
                        "--",
                        "src",
                        "tests",
                    ],
                )
                .await?;
                let unique = |dir: &str| -> Result<String> {
                    let mut paths = tree.split_terminator('\0').filter(|p| {
                        p.starts_with(dir) && p.ends_with(".py") && !p.ends_with("/__init__.py")
                    });
                    match (paths.next(), paths.next()) {
                        (Some(path), None) => Ok(path.to_owned()),
                        _ => Err("specify --file and --test for this repository".into()),
                    }
                };
                (unique("src/")?, unique("tests/")?)
            }
            _ => return Err("supply both --file and --test".into()),
        };
        if !valid_path(&file) || !valid_path(&test) || file.eq_ignore_ascii_case(&test) {
            return Err("expected two distinct repository-relative Python files".into());
        }
        let source = read_blob(&spec.repo, &base, &file).await?;
        let tests = read_blob(&spec.repo, &base, &test).await?;
        check_source(&source)?;
        let mut project = Self {
            spec,
            file,
            test,
            base,
            source,
            tests,
            modules: Vec::new(),
            candidate_checks: 0,
        };
        project.add_modules(&spec.shared_modules).await?;
        Ok(project)
    }
    // Compare the pinned visible inputs before combining two independently tested edits.
    pub(super) fn same_snapshot(&self, other: &Self) -> bool {
        self.base == other.base
            && self.file == other.file
            && self.source == other.source
            && self.modules == other.modules
    }

    async fn add_modules(&mut self, paths: &[String]) -> Result<()> {
        for name in paths {
            let text = read_blob(&self.spec.repo, &self.base, name).await?;
            self.modules.push((name.clone(), text));
        }
        Ok(())
    }
    pub async fn holdout(&self) -> Result<Option<(Self, Check)>> {
        let Some(path) = &self.spec.holdout else {
            return Ok(None);
        };
        if !valid_path(path)
            || path.eq_ignore_ascii_case(&self.file)
            || path.eq_ignore_ascii_case(&self.test)
        {
            return Err("expected a distinct repository-relative holdout file".into());
        }
        let tests = read_blob(&self.spec.repo, &self.base, path).await?;
        if tests == self.tests {
            return Err("holdout duplicates the visible tests".into());
        }
        let mut suite = Self {
            spec: self.spec,
            base: self.base.clone(),
            file: self.file.clone(),
            source: self.source.clone(),
            test: path.clone(),
            tests,
            modules: self.modules.clone(),
            candidate_checks: 0,
        };
        suite.add_modules(&self.spec.holdout_modules).await?;
        let original = suite.verify(None).await?;
        if original.rejected || original.errors != 0 {
            return Err("invalid holdout baseline".into());
        }
        Ok(Some((suite, original)))
    }

    pub async fn accepts(
        &mut self,
        original: &Check,
        candidate: (&str, &str, usize),
    ) -> Result<bool> {
        let check = self.verify(Some(candidate)).await?;
        Self::accepted(original, check)
    }

    fn accepted(original: &Check, check: Check) -> Result<bool> {
        if check.rejected
            || check.errors != 0
            || check.tests != original.tests
            || check.suite != original.suite
        {
            return Err("independent verification failed or suite changed".into());
        }
        Ok(check.passed && check.failures == 0)
    }

    pub async fn ensure_current(&self) -> Result<()> {
        check_head(&self.spec.repo, &self.base).await
    }
    // A schema example is a hint only. Never redirect a submitted edit.
    pub fn example_line(&self, baseline: &Check) -> usize {
        if self.spec.symbol.is_some() {
            return baseline
                .return_line
                .filter(|n| {
                    n.checked_sub(1)
                        .and_then(|i| self.source.lines().nth(i))
                        .is_some_and(is_return)
                })
                .unwrap_or(2);
        }
        self.unscoped_example_line()
    }
    fn unscoped_example_line(&self) -> usize {
        let mut lines = self
            .source
            .lines()
            .enumerate()
            .filter(|(_, s)| is_return(s));
        match (lines.next(), lines.next()) {
            (Some((i, _)), None) => i + 1,
            _ => 2,
        }
    }
    // Match only the complete, reviewed three-line module and one literal setting.
    pub(super) async fn subtraction(&self, import_line: usize) -> Result<Edit> {
        let mismatch = "unsupported subtraction contract";
        let symbol = self.spec.symbol.as_deref().ok_or(mismatch)?;
        let [(path, setting)] = self.modules.as_slice() else {
            return Err(mismatch.into());
        };
        let module = self
            .source
            .strip_prefix("from ")
            .and_then(|s| s.split_once(" import "))
            .ok_or(mismatch)?
            .0;
        let implementation = self
            .tests
            .lines()
            .nth(import_line.checked_sub(1).ok_or(mismatch)?)
            .filter(|line| !line.contains(','))
            .and_then(|line| line.strip_prefix("from "))
            .and_then(|s| s.split_once(" import "))
            .ok_or(mismatch)?
            .0;
        let mut paths = Vec::new();
        for (name, approved) in [(module, path), (implementation, &self.file)] {
            let leaves = crate::ask::module_paths(name).ok_or(mismatch)?;
            if !leaves.contains(approved) {
                return Err(mismatch.into());
            }
            paths.extend(leaves);
            for (end, _) in name.match_indices('.') {
                paths.extend(crate::ask::module_paths(&name[..end]).ok_or(mismatch)?);
            }
        }
        // unittest discovery also prepends each suite's directory to sys.path.
        let roots = paths.len();
        for test in [&self.test, self.spec.holdout.as_ref().ok_or(mismatch)?] {
            if let Some((dir, _)) = test.rsplit_once('/') {
                for i in (0..roots).step_by(2) {
                    paths.push(format!("{dir}/{}", paths[i]));
                }
            }
        }
        let (unit, value) = setting
            .strip_suffix("\n")
            .and_then(|s| s.split_once(" = "))
            .ok_or(mismatch)?;
        if !unit.starts_with(|c: char| c.is_ascii_uppercase())
            || !unit
                .bytes()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
            || value.is_empty()
            || value.starts_with('0')
            || !value.bytes().all(|c| c.is_ascii_digit())
            || self.spec.goal
                != format!(
                    "Subtract {unit} from x with a minimum result of 0. Input x is a plain integer."
                )
            || self.source
                != format!("from {module} import {unit}\ndef {symbol}(x):\n    return x - {unit}\n")
        {
            return Err(mismatch.into());
        }
        // Inspect bounded tree metadata only. Never load competing Python artifacts.
        let tree = git(
            &self.spec.repo,
            &["ls-tree", "-r", "--name-only", "-z", &self.base],
        )
        .await?;
        for entry in tree.split_terminator('\0') {
            if entry == path || entry == self.file {
                continue;
            }
            if shadows(entry, &paths) {
                return Err(mismatch.into());
            }
        }
        Ok(Edit {
            line: 3,
            replacement: format!("return x - {unit} if x > {unit} else 0"),
        })
    }

    pub fn proposal(&self, e: Edit) -> std::result::Result<(String, String, usize), &'static str> {
        let mut lines: Vec<_> = self.source.lines().collect();
        let i = e.line.checked_sub(1).ok_or("invalid_edit")?;
        let old = *lines.get(i).ok_or("invalid_edit")?;
        let indent = &old[..old.len() - old.trim_start().len()];
        let new = format!("{indent}{}", e.replacement.trim_start());
        if !is_return(old)
            || !is_return(&new)
            || new.len() > 512
            || e.replacement.chars().any(char::is_control)
        {
            return Err("invalid_edit");
        }
        if old == new {
            return Err("unchanged");
        }
        let patch = render_patch(&self.file, &lines, &[(i, &new)]);
        lines[i] = &new;
        Ok((patch, lines.join("\n") + "\n", e.line))
    }
    pub(super) async fn combined_patch(
        &self,
        expected: &str,
        mut positions: [usize; 2],
    ) -> Result<String> {
        positions.sort_unstable();
        let lines: Vec<_> = self.source.lines().collect();
        let final_lines: Vec<_> = expected.lines().collect();
        if positions[0] == 0
            || positions[0] == positions[1]
            || positions[1] > lines.len()
            || lines.len() != final_lines.len()
        {
            return Err("invalid combined edit positions".into());
        }
        let edits = positions.map(|n| (n - 1, final_lines[n - 1]));
        let patch = render_patch(&self.file, &lines, &edits);
        // Replaying on the unmodified snapshot must reproduce the exact tested bytes.
        self.stage(Some((&patch, expected, positions[0]))).await?;
        Ok(patch)
    }

    // Start with the shared snapshot. Never pool the individual holdout suites.
    pub(super) async fn cross_file(
        mut self,
        other: Self,
        pair: &super::plan::Integration,
        patch: &str,
        [first, second]: [String; 2],
    ) -> Result<bool> {
        if self.base != other.base || self.file == other.file || self.modules != other.modules {
            return Err("inconsistent integration inputs".into());
        }
        self.ensure_current().await?;
        self.test.clone_from(&pair.test);
        self.tests = read_blob(&self.spec.repo, &self.base, &self.test).await?;
        self.add_modules(&pair.private_modules).await?;
        let second_index = self.modules.len();
        self.modules.push((other.file, other.source));
        let baseline = self.verify(None).await?;
        if baseline.rejected || baseline.errors != 0 {
            return Err("invalid integration baseline".into());
        }
        let (temp, _) = self.stage(None).await?;
        self.source = first;
        self.modules[second_index].1 = second;
        // Each replacement has already passed AST validation and both individual
        // suites. Require exact byte equality before running them together.
        self.apply(&temp.path().canonicalize()?, patch, &self.source)
            .await?;
        Self::accepted(&baseline, self.run_suite(temp, 0).await?)
    }

    async fn stage(
        &self,
        candidate: Option<(&str, &str, usize)>,
    ) -> Result<(tempfile::TempDir, usize)> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        for (name, text) in [(&self.file, &self.source), (&self.test, &self.tests)]
            .into_iter()
            .chain(self.modules.iter().map(|(name, text)| (name, text)))
        {
            let path = root.join(name);
            fs::create_dir_all(path.parent().ok_or("invalid path")?)?;
            fs::write(path, text)?;
        }
        let mut line = 0;
        if let Some((patch, expected, changed)) = candidate {
            self.apply(&root, patch, expected).await?;
            line = changed;
        }
        Ok((temp, line))
    }
    async fn apply(&self, root: &Path, patch: &str, expected: &str) -> Result<()> {
        let diff = root.join(".catd.patch");
        fs::write(&diff, patch)?;
        git(root, &["apply", "--whitespace=nowarn", ".catd.patch"]).await?;
        fs::remove_file(diff)?;
        if fs::read_to_string(root.join(&self.file))? != expected
            || fs::read_to_string(root.join(&self.test))? != self.tests
            || self.modules.iter().any(|(name, text)| {
                fs::read(root.join(name)).as_deref().ok() != Some(text.as_bytes())
            })
        {
            return Err("patch replay mismatch".into());
        }
        Ok(())
    }

    pub async fn verify(&mut self, candidate: Option<(&str, &str, usize)>) -> Result<Check> {
        let (temp, line) = self.stage(candidate).await?;
        let result = self.run_suite(temp, line).await?;
        if candidate.is_some() {
            self.candidate_checks += 1;
        }
        Ok(result)
    }

    async fn run_suite(&self, temp: tempfile::TempDir, line: usize) -> Result<Check> {
        let root = temp.path().canonicalize()?;
        // Send the pinned source over an anonymous file, outside the project.
        // Both runs consume and close it before importing any project code.
        let mut original = tempfile::tempfile()?;
        writeln!(original, "{line}")?;
        // Only visible, planned baselines can supply a model hint.
        let allow_hint =
            line == 0 && self.spec.symbol.is_some() && self.spec.test.as_ref() == Some(&self.test);
        writeln!(original, "{allow_hint}")?;
        let paths: Vec<_> = self.modules.iter().map(|(name, _)| name).collect();
        writeln!(original, "{}", serde_json::to_string(&paths)?)?;
        writeln!(original, "{}", self.spec.local_rule.is_some())?;
        original.write_all(self.source.as_bytes())?;
        original.rewind()?;
        let mut cmd = sandbox(&root)?;
        cmd.stdin(original);
        cmd.args([
            "-I",
            "-B",
            "-S",
            "-c",
            include_str!("verify.py"),
            &self.file,
            &self.test,
        ]);
        if let Some(symbol) = &self.spec.symbol {
            cmd.arg(symbol);
        }
        let out = tokio::time::timeout(Duration::from_secs(10), capture(&mut cmd, &root, 4096))
            .await
            .map_err(|_| "test timeout")??;
        let result: Check = serde_json::from_str(&out).map_err(|_| "invalid test receipt")?;
        if !result.rejected && (result.tests == 0 || result.suite.is_empty()) {
            return Err("no verified tests".into());
        }
        Ok(result)
    }
}

#[cfg(target_os = "macos")]
fn sandbox(root: &Path) -> Result<Command> {
    let framework =
        Path::new("/Library/Developer/CommandLineTools/Library/Frameworks/Python3.framework");
    let python = framework
        .join("Versions/Current/Resources/Python.app/Contents/MacOS/Python")
        .canonicalize()?;
    let mut cmd = Command::new("/usr/bin/sandbox-exec");
    for (k, p) in [
        ("PYTHON", python.as_path()),
        ("FRAMEWORK", framework),
        ("ROOT", root),
    ] {
        cmd.arg("-D")
            .arg(format!("{k}={}", p.to_str().ok_or("non-UTF8 path")?));
    }
    cmd.args(["-p", include_str!("macos.sb")]).arg(python);
    Ok(cmd)
}
#[cfg(target_os = "linux")]
fn sandbox(root: &Path) -> Result<Command> {
    if !Path::new("/usr/bin/bwrap").is_file() {
        return Err("repair requires bubblewrap at /usr/bin/bwrap".into());
    }
    let mut cmd = Command::new("/usr/bin/bwrap");
    cmd.args([
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--cap-drop",
        "ALL",
        "--ro-bind",
        "/usr",
        "/usr",
        "--ro-bind-try",
        "/lib",
        "/lib",
        "--ro-bind-try",
        "/lib64",
        "/lib64",
        "--dev",
        "/dev",
        "--ro-bind",
    ])
    .arg(root)
    .args(["/work", "--chdir", "/work", "--", "/usr/bin/python3"]);
    Ok(cmd)
}
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn sandbox(_root: &Path) -> Result<Command> {
    Err("no supported test sandbox on this platform".into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn patch_merges_touching_hunks_but_omits_even_a_single_gap_line() {
        let lines = ["one", "2", "3", "4", "gap", "6", "7", "8", "nine"];
        let touching = render_patch("a.py", &lines, &[(0, "a"), (7, "b")]);
        assert!(touching.contains("@@ -1,9 +1,9 @@\n-one\n+a\n"));
        let separate = render_patch("a.py", &lines, &[(0, "a"), (8, "b")]);
        assert!(!separate.contains("gap"));
        assert!(separate.contains("@@ -1,4 +1,4 @@"));
        assert!(separate.contains("@@ -6,4 +6,4 @@"));
    }

    #[tokio::test]
    async fn replay_only_changes_the_selected_blob_in_a_fresh_directory() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let mut spec = Repair {
            goal: "fix".into(),
            plan_stdin: false,
            review_patch: false,
            also: Vec::new(),
            compact_repeats: false,
            record_experience: false,
            verify_pair: false,
            preflight_integration: false,
            integration: None,
            symbol: None,
            holdout_modules: Vec::new(),
            shared_modules: Vec::new(),
            repo: root.into(),
            file: None,
            test: None,
            holdout: None,
            expect_head: None,
            model: Some("fixture".into()),
            local_rule: None,
            port: 1.try_into()?,
            attempts: 2,
            max_output_tokens: None,
            timeout_secs: 30,
        };
        assert!(Project::load(&spec).await.is_err());
        git(root, &["init", "-q"]).await?;
        fs::create_dir(root.join("src"))?;
        fs::create_dir(root.join("tests"))?;
        let file = "src/example.py";
        let test = "tests/test_example.py";
        fs::write(root.join(file), "def inc(x):\n    return x - 1\n")?;
        fs::write(
            root.join(test),
            "import unittest\nfrom example import inc\nclass Case(unittest.TestCase):\n    def test_one(self): self.assertEqual(inc(1),2)\n",
        )?;
        let commit = [
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ];
        git(root, &["add", "."]).await?;
        git(root, &commit).await?;
        fs::write(root.join(file), "uncommitted")?;
        let mut project = Project::load(&spec).await?;
        let mut peer = Project::load(&spec).await?;
        assert!(project.same_snapshot(&peer));
        peer.modules.push(("policy.py".into(), "RATE = 4".into()));
        assert!(!project.same_snapshot(&peer));
        project.modules.clone_from(&peer.modules);
        assert!(project.same_snapshot(&peer));
        peer.modules[0].1 = "RATE = 5".into();
        assert!(!project.same_snapshot(&peer));
        project.modules.clear();
        let original = project.source.clone();
        for (source, expected) in [
            ("return_value = 1\n", 2),
            ("# imported policy\ndef inc(x):\n    return(x)\n", 3),
            (
                "def inc(x):\n    if x:\n        return-x\n    return 1\n",
                2,
            ),
        ] {
            project.source = source.into();
            assert_eq!(project.unscoped_example_line(), expected);
        }
        let oversized = format!("return {}", "x".repeat(506));
        project.source = format!("{oversized}\n");
        assert_eq!(
            project
                .proposal(Edit {
                    line: 1,
                    replacement: oversized
                })
                .unwrap_err(),
            "invalid_edit"
        );
        project.source = original;
        project.ensure_current().await?;
        let edit = |line, replacement: &str| {
            project.proposal(Edit {
                line,
                replacement: replacement.into(),
            })
        };
        for (line, value) in [
            (0, "return x"),
            (3, "return x"),
            (1, "return x"),
            (2, "\treturn x - 1"),
            (2, "return x - 1\n"),
            (2, "pass"),
            (2, "return x\npass"),
        ] {
            assert_eq!(edit(line, value).unwrap_err(), "invalid_edit");
        }
        for value in ["return x - 1", "  return x - 1", "    return x - 1"] {
            assert_eq!(edit(2, value).unwrap_err(), "unchanged");
        }
        let (patch, expected, n) = edit(2, "return x + 1").unwrap();
        for dir in ["baseline.txt", "change.patch"] {
            let nested = Project {
                spec: &spec,
                file: format!("{dir}/app.py"),
                test: test.into(),
                base: project.base.clone(),
                source: project.source.clone(),
                tests: project.tests.clone(),
                modules: Vec::new(),
                candidate_checks: 0,
            };
            let (diff, text, line) = nested
                .proposal(Edit {
                    line: 2,
                    replacement: "return x + 1".into(),
                })
                .unwrap();
            let (copy, _) = nested.stage(Some((&diff, &text, line))).await?;
            assert_eq!(
                fs::read_to_string(copy.path().join(&nested.file))?,
                expected
            );
        }
        let (stage, _) = project.stage(Some((&patch, &expected, n))).await?;
        assert_eq!(
            fs::read_to_string(stage.path().join(file))?,
            "def inc(x):\n    return x + 1\n"
        );
        assert_eq!(fs::read_dir(stage.path())?.count(), 2);
        assert_eq!(fs::read_to_string(root.join(file))?, "uncommitted");
        assert!(project.stage(Some((&patch, "wrong", n))).await.is_err());
        assert!(
            capture(Command::new("git").arg("--version"), root, 2)
                .await
                .is_err()
        );
        fs::write(root.join("src/other.py"), "pass\n")?;
        git(root, &["add", "src/other.py"]).await?;
        git(root, &commit).await?;
        assert!(project.ensure_current().await.is_err());
        assert!(Project::load(&spec).await.is_err());
        let reviewed = project.base.clone();
        spec.test = Some(test.into());
        for bad in ["../x.py", ".git/x.py", test, "absent.py"] {
            spec.file = Some(bad.into());
            assert!(Project::load(&spec).await.is_err());
        }
        spec.file = Some(file.into());
        let project = Project::load(&spec).await?;
        assert_eq!(project.file, file);
        let current = project.base.clone();
        for stale in [reviewed, current[..8].to_owned(), "HEAD".to_owned()] {
            spec.expect_head = Some(stale);
            let err = Project::load(&spec)
                .await
                .err()
                .expect("unreviewed revision accepted");
            assert_eq!(err.to_string(), "HEAD differs from the reviewed commit");
        }
        spec.expect_head = Some(current.clone());
        assert_eq!(Project::load(&spec).await?.base, current);
        Ok(())
    }
}
