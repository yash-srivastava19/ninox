use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::config::{Project, Runner, Watch};
use crate::forge;
use crate::git::git;
use crate::issue;
use crate::landing;
use crate::ledger;
use crate::pr;
use crate::run;

enum Gate {
    Pass,
    Fail(String),
    Skipped,
    NotNeeded,
}

pub struct Held {
    pub name: String,
    pub flag: String,
    pub files: Vec<String>,
}

pub struct Assessment {
    pub title: String,
    pub branch: String,
    pub head: String,
    pub base: String,
    pub held: Vec<Held>,
    pub report: String,
    pub failures: String,
    pub gates: std::collections::BTreeMap<String, String>,
    pub risk_class: Option<String>,
    pub ticket: Option<String>,
    pub touched: Vec<String>,
    _lock: Lock,
}

pub fn run(project: &Project, args: &[String]) -> Result<(), String> {
    let usage = || {
        format!(
            "usage: ninox {} review N [--runner claude|codex|grok] [--findings K]",
            project.name
        )
    };
    let (number, rest) = args.split_first().ok_or_else(usage)?;
    let number: u32 = number.parse().map_err(|_| usage())?;
    let (mut runner, mut findings) = (None, None);
    for pair in rest.chunks(2) {
        match pair {
            [flag, value] if flag == "--runner" => runner = Some(Runner::parse(value)?),
            [flag, value] if flag == "--findings" => {
                findings = Some(value.parse::<u32>().map_err(|_| usage())?);
            }
            _ => return Err(usage()),
        }
    }
    let assessment = assess(project, number)?;
    println!("{}", assessment.report);
    let mut row = row(project, number, &assessment);
    if let Some(runner) = runner {
        row.runner = runner.name().to_string();
    }
    row.findings = findings;
    ledger::record(&row);
    if assessment.failures.is_empty() {
        Ok(())
    } else {
        Err(assessment.failures)
    }
}

pub fn row(project: &Project, number: u32, assessment: &Assessment) -> ledger::Row {
    let ticket = assessment.ticket.as_deref();
    let mut row = ledger::new_row(
        project,
        "review",
        ticket,
        Some(number),
        Some(&assessment.head),
    );
    row.risk_class = assessment.risk_class.clone();
    row.gates = Some(assessment.gates.clone());
    row
}

pub fn cache_dir(project: &Project) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join(".cache/ninox").join(&project.name)
}

pub fn fetch_base(project: &Project) -> Result<String, String> {
    let (remote, branch) = project.base.split_once('/').unwrap_or(("origin", "main"));
    git(&project.path, &["fetch", "-q", remote, branch])?;
    Ok(git(&project.path, &["rev-parse", &project.base])?
        .trim()
        .to_string())
}

pub fn assess(project: &Project, number: u32) -> Result<Assessment, String> {
    let root = project.path.as_path();
    let (remote, branch) = project.base.split_once('/').unwrap_or(("origin", "main"));
    let lock = Lock::take(&cache_dir(project).join("locks"), number)?;
    let view = forge::view_pr(project, number)?;
    if let Some(wrong) = landing::wrong_base(&view, &project.base) {
        return Err(wrong.to_string());
    }
    let title = view["title"].as_str().unwrap_or_default();
    let body = view["body"].as_str().unwrap_or_default();
    git(root, &["fetch", "-q", remote, branch])?;
    let fetched = format!("refs/ninox/pr-{number}");
    git(
        root,
        &[
            "fetch",
            "-q",
            remote,
            &format!("+pull/{number}/head:{fetched}"),
        ],
    )?;
    let head = git(root, &["rev-parse", &fetched])?.trim().to_string();
    let listed = view["headRefOid"].as_str().unwrap_or_default();
    if listed.is_empty() {
        return Err("refused, PR unreadable: the PR view has no head commit".to_string());
    }
    if listed != head {
        return Err(format!(
            "refused, changed head: the PR listed {listed}, the fetch gave {head}; rerun"
        ));
    }
    let base = git(root, &["rev-parse", &project.base])?.trim().to_string();

    let tree = Worktree::add(project, number, &base)?;
    let conflicts = merge(tree.path(), &head)?;
    let touched: Vec<String> = if conflicts.is_empty() {
        let names = git(
            tree.path(),
            &[
                "diff",
                "--cached",
                "--name-only",
                "--no-renames",
                "--ignore-submodules=none",
                "HEAD",
            ],
        )?;
        names.lines().map(str::to_string).collect()
    } else {
        Vec::new()
    };
    let mut gates = Vec::new();
    for gate in &project.review.gates {
        let outcome = if !conflicts.is_empty() {
            Gate::Skipped
        } else if !applies(&gate.paths, &touched) {
            Gate::NotNeeded
        } else {
            run_gate(project, tree.path(), gate, title, body)?
        };
        gates.push((gate.name.as_str(), outcome));
    }
    let held = held_files(project, tree.path())?;
    let staged = git(tree.path(), &["diff", "--cached", "--name-only", "HEAD"])?;
    let risk_class = ledger::risk_class(&project.ship, &staged.lines().collect::<Vec<_>>());
    let recorded = gates
        .iter()
        .filter_map(|(name, gate)| match gate {
            Gate::Pass => Some((name.to_string(), "pass".to_string())),
            Gate::Fail(_) => Some((name.to_string(), "fail".to_string())),
            Gate::Skipped | Gate::NotNeeded => None,
        })
        .collect();

    let ci = pr::ci_state(&view["statusCheckRollup"]);
    let missing =
        landing::missing_required(&view["statusCheckRollup"], &project.review.required_checks);
    let mut report = vec![verdict(&view, number, &conflicts, &gates, ci, &missing)];
    for held in &held {
        report.push(format!("{}\n{}", held.name, held.files.join("\n")));
    }
    let changed: Vec<String> = held.iter().flat_map(|h| h.files.clone()).collect();
    if !changed.is_empty() {
        report.push(changed_diff(tree.path(), &changed)?);
    }
    Ok(Assessment {
        title: title.to_string(),
        branch: view["headRefName"].as_str().unwrap_or_default().to_string(),
        head,
        base,
        failures: failure_details(&conflicts, &gates),
        held,
        gates: recorded,
        risk_class,
        ticket: issue::in_title(&project.tracker.key_prefix, title),
        report: report.join("\n"),
        touched,
        _lock: lock,
    })
}

fn gate_tmpdir(project: &Project) -> PathBuf {
    cache_dir(project).join("tmp")
}

fn expand_private(part: &str, private: &BTreeMap<String, PathBuf>) -> String {
    private
        .iter()
        .fold(part.replace("{tree}", "."), |part, (key, path)| {
            part.replace(&format!("{{{key}}}"), &path.to_string_lossy())
        })
}

fn applies(paths: &[String], touched: &[String]) -> bool {
    paths.is_empty()
        || touched
            .iter()
            .any(|file| paths.iter().any(|prefix| file.starts_with(prefix)))
}

fn run_gate(
    project: &Project,
    tree: &Path,
    gate: &crate::config::ReviewGate,
    title: &str,
    body: &str,
) -> Result<Gate, String> {
    let cache = cache_dir(project)
        .join("review")
        .join(tree.file_name().unwrap_or_default());
    let cache = cache.to_string_lossy();
    let mut vars: Vec<(String, String)> = gate
        .env
        .iter()
        .map(|(key, value)| {
            let value = value
                .replace("{cache}", &cache)
                .replace("{base}", &project.base);
            (key.clone(), value)
        })
        .collect();
    if !vars.iter().any(|(key, _)| key == "TMPDIR") {
        let scratch = gate_tmpdir(project);
        let _ = std::fs::create_dir_all(&scratch);
        vars.push(("TMPDIR".to_string(), scratch.to_string_lossy().into_owned()));
    }
    if gate.pr_text {
        vars.push(("PR_TITLE".to_string(), title.to_string()));
        vars.push(("PR_BODY".to_string(), body.to_string()));
    }
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let command: Vec<String> = gate
        .command
        .iter()
        .map(|part| expand_private(part, &project.private))
        .collect();
    let (program, args) = command.split_first().ok_or("empty gate command")?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let started = (std::time::Instant::now(), std::time::SystemTime::now());
    let outcome = run::capture_with_env(program, &args, tree, &vars)?;
    let slept = slept_seconds(started.0.elapsed(), started.1.elapsed().unwrap_or_default());
    record_duration(project, tree, &gate.name, started.0.elapsed(), outcome.ok);
    Ok(if outcome.ok {
        Gate::Pass
    } else if let Some(seconds) = slept {
        let mut text = format!("machine slept during the gate (about {seconds}s), rerun");
        if let Some(log) = save_gate_log(project, tree, &gate.name, &outcome.output) {
            text.push_str(&format!("\nfull output: {}", log.display()));
        }
        Gate::Fail(text)
    } else {
        let mut text = run::salient(&outcome.output);
        if let Some(log) = save_gate_log(project, tree, &gate.name, &outcome.output) {
            text.push_str(&format!("\nfull output: {}", log.display()));
        }
        Gate::Fail(text)
    })
}

fn record_duration(
    project: &Project,
    tree: &Path,
    gate: &str,
    elapsed: std::time::Duration,
    passed: bool,
) {
    use std::io::Write;
    let dir = cache_dir(project).join("gate-logs");
    let _ = std::fs::create_dir_all(&dir);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let tree = tree.file_name().unwrap_or_default().to_string_lossy();
    let line = format!(
        "{stamp} {tree} {gate} {}s {}\n",
        elapsed.as_secs(),
        if passed { "pass" } else { "fail" }
    );
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("durations.log"))
    {
        let _ = file.write_all(line.as_bytes());
    }
}

const SLEPT_AFTER_SECS: u64 = 30;

fn slept_seconds(monotonic: std::time::Duration, wall: std::time::Duration) -> Option<u64> {
    let gap = wall.saturating_sub(monotonic).as_secs();
    (gap > SLEPT_AFTER_SECS).then_some(gap)
}

fn save_gate_log(project: &Project, tree: &Path, gate: &str, output: &str) -> Option<PathBuf> {
    let dir = cache_dir(project).join("gate-logs");
    std::fs::create_dir_all(&dir).ok()?;
    let tree = tree.file_name()?.to_string_lossy();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let path = dir.join(format!("{tree}-{gate}-{stamp}.log"));
    std::fs::write(&path, output).ok()?;
    Some(path)
}

struct Lock(PathBuf);

impl Lock {
    fn take(dir: &Path, number: u32) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        let path = dir.join(format!("review-{number}.pid"));
        for _ in 0..2 {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut file) => {
                    use std::io::Write;
                    let _ = write!(file, "{}", std::process::id());
                    return Ok(Lock(path));
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let holder = std::fs::read_to_string(&path).unwrap_or_default();
                    let alive = holder.trim().parse::<u32>().is_ok_and(|pid| {
                        pid != std::process::id() && Path::new(&format!("/proc/{pid}")).exists()
                    });
                    if alive {
                        return Err(format!(
                            "#{number} is already being checked (pid {}); wait for it, they share one tree",
                            holder.trim()
                        ));
                    }
                    let _ = std::fs::remove_file(&path);
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        Err(format!("cannot lock the review of #{number}"))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct Worktree {
    root: PathBuf,
    path: PathBuf,
}

impl Worktree {
    fn add(project: &Project, number: u32, base: &str) -> Result<Self, String> {
        let tree = Worktree {
            root: project.path.clone(),
            path: cache_dir(project).join(format!("tree-{number}")),
        };
        tree.remove();
        let location = tree.path.to_string_lossy().into_owned();
        git(
            &tree.root,
            &["worktree", "add", "-q", "--detach", &location, base],
        )?;
        Ok(tree)
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn remove(&self) {
        let location = self.path.to_string_lossy().into_owned();
        let _ = run::capture(
            "git",
            &["worktree", "remove", "--force", &location],
            &self.root,
        );
        let _ = std::fs::remove_dir_all(&self.path);
        let _ = run::capture("git", &["worktree", "prune"], &self.root);
    }
}

impl Drop for Worktree {
    fn drop(&mut self) {
        self.remove();
    }
}

fn merge(tree: &Path, head: &str) -> Result<Vec<String>, String> {
    let merged = run::capture("git", &["merge", "--no-commit", "--no-ff", head], tree)?;
    if merged.ok {
        return Ok(Vec::new());
    }
    let unmerged = git(tree, &["diff", "--name-only", "--diff-filter=U"])?;
    let files: Vec<String> = unmerged.lines().map(str::to_string).collect();
    if files.is_empty() {
        return Err(format!(
            "git merge failed\n{}",
            run::salient(&merged.output)
        ));
    }
    Ok(files)
}

fn held_files(project: &Project, tree: &Path) -> Result<Vec<Held>, String> {
    let status = git(tree, &["diff", "--cached", "--name-status", "HEAD"])?;
    Ok(classify(&project.review.watch, &status, |path| {
        let old = git(tree, &["show", &format!("HEAD:{path}")]).ok()?;
        let new = git(tree, &["show", &format!(":{path}")]).ok()?;
        Some((old, new))
    }))
}

fn classify(
    watches: &[Watch],
    name_status: &str,
    versions: impl Fn(&str) -> Option<(String, String)>,
) -> Vec<Held> {
    let mut held: Vec<Held> = watches
        .iter()
        .map(|watch| Held {
            name: watch.name.clone(),
            flag: watch.flag.clone(),
            files: Vec::new(),
        })
        .collect();
    for line in name_status.lines() {
        let mut fields = line.split('\t');
        let (Some(status), Some(path)) = (fields.next(), fields.next_back()) else {
            continue;
        };
        if status.starts_with('A') {
            continue;
        }
        let claimed = watches.iter().position(|watch| {
            path.starts_with(&watch.prefix)
                && path.ends_with(&watch.suffix)
                && changed(watch, status, path, &versions)
        });
        if let Some(index) = claimed {
            held[index].files.push(path.to_string());
        }
    }
    held.retain(|held| !held.files.is_empty());
    held
}

fn changed(
    watch: &Watch,
    status: &str,
    path: &str,
    versions: &impl Fn(&str) -> Option<(String, String)>,
) -> bool {
    let Some(section) = &watch.section else {
        return true;
    };
    match versions(path).filter(|_| status == "M") {
        Some((old, new)) => self::section(&old, section) != self::section(&new, section),
        None => true,
    }
}

fn section(golden: &str, name: &str) -> Option<String> {
    let wanted = format!("== {name} ==");
    let mut body: Option<String> = None;
    let mut inside = false;
    for line in golden.split_inclusive('\n') {
        let text = line.trim_end();
        if text.len() > 6 && text.starts_with("== ") && text.ends_with(" ==") {
            inside = text == wanted;
            if inside {
                body = Some(String::new());
            }
        } else if inside && let Some(body) = &mut body {
            body.push_str(line);
        }
    }
    body
}

fn changed_diff(tree: &Path, paths: &[String]) -> Result<String, String> {
    let mut args = vec!["diff", "--cached", "--no-color", "-U1", "HEAD", "--"];
    args.extend(paths.iter().map(String::as_str));
    git(tree, &args)
}

fn verdict(
    view: &serde_json::Value,
    number: u32,
    conflicts: &[String],
    gates: &[(&str, Gate)],
    ci: &str,
    missing: &[String],
) -> String {
    let state = |gate: &Gate| match gate {
        Gate::Pass => "pass",
        Gate::Fail(_) => "FAIL",
        Gate::Skipped => "skipped",
        Gate::NotNeeded => "not needed",
    };
    let merge = if conflicts.is_empty() {
        "clean".to_string()
    } else {
        format!("CONFLICT {}", conflicts.join(", "))
    };
    let mut parts = vec![format!("merge {merge}")];
    parts.extend(
        gates
            .iter()
            .map(|(name, gate)| format!("{name} {}", state(gate))),
    );
    parts.push(format!("ci {ci}"));
    if !missing.is_empty() {
        parts.push(format!("missing check {}", missing.join(", ")));
    }
    format!(
        "#{} {} (+{} -{}, {} files)\n{}",
        view["number"].as_u64().unwrap_or(number.into()),
        view["title"].as_str().unwrap_or_default(),
        view["additions"].as_u64().unwrap_or_default(),
        view["deletions"].as_u64().unwrap_or_default(),
        view["files"].as_array().map_or(0, Vec::len),
        parts.join(" | ")
    )
}

fn failure_details(conflicts: &[String], gates: &[(&str, Gate)]) -> String {
    let mut details = Vec::new();
    if !conflicts.is_empty() {
        details.push(format!("CONFLICT\n{}", conflicts.join("\n")));
    }
    for (name, gate) in gates {
        if let Gate::Fail(text) = gate {
            details.push(format!("FAIL {name}\n{text}"));
        }
    }
    details.join("\n")
}

#[cfg(test)]
mod tests {
    use super::{classify, section};
    use crate::config::Watch;

    fn watches() -> Vec<Watch> {
        let make = |name: &str, section: Option<&str>, flag: &str| Watch {
            name: name.to_string(),
            prefix: "cases/".to_string(),
            suffix: ".expected".to_string(),
            section: section.map(String::from),
            flag: flag.to_string(),
        };
        vec![
            make("run", Some("run"), "--run-changes-ok"),
            make("emit", None, "--goldens-ok"),
        ]
    }

    #[test]
    fn reads_a_named_section() {
        let golden = "== emit ==\nc\n== run ==\nout\n";
        assert_eq!(section(golden, "run").as_deref(), Some("out\n"));
        assert_eq!(section(golden, "none"), None);
    }

    #[test]
    fn a_changed_run_section_is_held_under_run_and_the_rest_under_emit() {
        let status =
            "A\tcases/new.expected\nM\tcases/r.expected\nM\tcases/e.expected\nM\tsrc/lib.rs\n";
        let held = classify(&watches(), status, |path| {
            Some(if path.contains("/r.") {
                ("== run ==\na\n".to_string(), "== run ==\nb\n".to_string())
            } else {
                (
                    "== emit ==\na\n== run ==\nx\n".to_string(),
                    "== emit ==\nb\n== run ==\nx\n".to_string(),
                )
            })
        });
        assert_eq!(held.len(), 2);
        assert_eq!(held[0].files, ["cases/r.expected"]);
        assert_eq!(held[1].files, ["cases/e.expected"]);
    }

    #[test]
    fn a_deleted_watched_file_counts_as_a_run_change() {
        let held = classify(&watches(), "D\tcases/gone.expected\n", |_| None);
        assert_eq!(held[0].files, ["cases/gone.expected"]);
    }
}

#[cfg(test)]
mod lock_tests {
    use super::Lock;

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ninox-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_second_review_of_the_same_pr_is_refused_while_the_first_runs() {
        let dir = dir("lock-held");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("review-7.pid"), "1").unwrap();
        let error = Lock::take(&dir, 7).err().unwrap();
        assert!(error.contains("already being checked (pid 1)"), "{error}");
        assert!(Lock::take(&dir, 8).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_lock_left_by_a_dead_process_is_taken_over_and_released_on_drop() {
        let dir = dir("lock-stale");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("review-7.pid"), "4294967294").unwrap();
        let lock = Lock::take(&dir, 7).unwrap();
        assert!(dir.join("review-7.pid").exists());
        drop(lock);
        assert!(!dir.join("review-7.pid").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod gate_path_tests {
    use super::{applies, expand_private};
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn a_gate_command_names_any_private_folder_and_the_tree() {
        let private = BTreeMap::from([
            ("bench".to_string(), PathBuf::from("/b")),
            ("verify".to_string(), PathBuf::from("/v")),
        ]);
        assert_eq!(
            expand_private("{verify}/verify.sh", &private),
            "/v/verify.sh"
        );
        assert_eq!(expand_private("{bench}/h.py {tree}", &private), "/b/h.py .");
    }

    #[test]
    fn a_gate_without_paths_always_runs() {
        assert!(applies(&[], &list(&["README.md"])));
        assert!(applies(&[], &[]));
    }

    #[test]
    fn a_gate_with_paths_runs_only_when_a_changed_file_starts_with_one() {
        let paths = list(&["compiler/src/check/verify", "compiler/src/emit_c"]);
        assert!(applies(
            &paths,
            &list(&["compiler/src/check/verify/walk.rs"])
        ));
        assert!(applies(
            &paths,
            &list(&["compiler/src/emit_c.rs", "README.md"])
        ));
        assert!(!applies(
            &paths,
            &list(&["compiler/src/check/body.rs", "std/math.rur"])
        ));
        assert!(!applies(&paths, &[]));
    }
}

#[cfg(test)]
mod tmpdir_tests {
    use super::gate_tmpdir;
    use crate::config;

    #[test]
    fn a_wall_clock_far_ahead_of_the_monotonic_clock_means_the_machine_slept() {
        use super::slept_seconds;
        use std::time::Duration;
        assert_eq!(
            slept_seconds(Duration::from_secs(100), Duration::from_secs(101)),
            None
        );
        assert_eq!(
            slept_seconds(Duration::from_secs(100), Duration::from_secs(130)),
            None
        );
        assert_eq!(
            slept_seconds(Duration::from_secs(100), Duration::from_secs(400)),
            Some(300)
        );
        assert_eq!(
            slept_seconds(Duration::from_secs(100), Duration::from_secs(50)),
            None
        );
    }

    #[test]
    fn gates_get_a_scratch_directory_in_the_cache_not_in_tmp() {
        let project = config::load("ruru").unwrap();
        let dir = gate_tmpdir(&project);
        assert!(dir.ends_with(".cache/ninox/ruru/tmp"), "{}", dir.display());
        assert!(!dir.starts_with("/tmp"));
    }
}
