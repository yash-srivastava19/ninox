use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{Project, Runner, Ship, ninox_root};
use crate::git::git;
use crate::run;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub ts: String,
    pub project: String,
    pub event: String,
    pub ticket: Option<String>,
    pub pr: Option<u32>,
    pub head: Option<String>,
    pub harness_version: Option<String>,
    pub risk_class: Option<String>,
    pub runner: String,
    pub model: Option<String>,
    pub tokens: Option<Tokens>,
    pub gates: Option<BTreeMap<String, String>>,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finding: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_changed_commits: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub findings: Option<u32>,
}

pub fn baseline_path() -> PathBuf {
    ninox_root().join("metrics").join("ledger.jsonl")
}

const LEDGER_FILE: &str = "NINOX_LEDGER";

pub fn live_path(project: &str) -> PathBuf {
    if let Some(file) = shared_file() {
        return file;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home)
        .join(".cache/ninox")
        .join(project)
        .join("ledger.jsonl")
}

/// Machines that share a ledger folder each write a file of their own, so no write is lost.
fn shared_file() -> Option<PathBuf> {
    std::env::var_os(LEDGER_FILE)
        .filter(|file| !file.is_empty())
        .map(PathBuf::from)
}

pub fn all_rows(project: &str) -> Vec<Row> {
    let Some(file) = shared_file() else {
        return read_all(&baseline_path(), &live_path(project));
    };
    let mut rows = read_rows(&baseline_path());
    rows.extend(read_dir_rows(file.parent().unwrap_or(Path::new("."))));
    rows
}

fn read_dir_rows(dir: &Path) -> Vec<Row> {
    let mut rows: Vec<Row> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|kind| kind == "jsonl"))
        .flat_map(|path| read_rows(&path))
        .collect();
    rows.sort_by(|a, b| a.ts.cmp(&b.ts));
    rows
}

fn read_all(baseline: &Path, live: &Path) -> Vec<Row> {
    let mut rows = read_rows(baseline);
    rows.extend(read_rows(live));
    rows
}

pub fn run(project: &Project, args: &[String]) -> Result<(), String> {
    if !args.is_empty() {
        return Err(format!("usage: ninox {} ledger", project.name));
    }
    println!("{}", summary(&all_rows(&project.name), &project.name));
    Ok(())
}

/// Per builder runner: PRs shipped, share whose first review passed every gate, mean findings.
pub fn runners_report(rows: &[Row], project: &str) -> String {
    let mine: Vec<&Row> = rows.iter().filter(|row| row.project == project).collect();
    let mut stats: BTreeMap<&str, (u32, u32, u32, u32)> = BTreeMap::new();
    let mut seen = Vec::new();
    for ship in mine.iter().filter(|row| row.event == "ship") {
        let Some(pr) = ship.pr.filter(|pr| !seen.contains(pr)) else {
            continue;
        };
        seen.push(pr);
        let reviews: Vec<&&Row> = mine
            .iter()
            .filter(|row| row.event == "review" && row.pr == Some(pr))
            .collect();
        let entry = stats.entry(ship.runner.as_str()).or_default();
        entry.0 += 1;
        if let Some(gates) = reviews.first().and_then(|row| row.gates.as_ref()) {
            entry.1 += u32::from(gates.values().all(|value| value == "pass"));
        }
        if let Some(found) = reviews.iter().rev().find_map(|row| row.findings) {
            entry.2 += found;
            entry.3 += 1;
        }
    }
    let lines: Vec<String> = stats
        .iter()
        .map(|(runner, (prs, first, found, counted))| {
            let rate = format!("{}%", first * 100 / prs);
            let mean = if *counted == 0 {
                "n/a".to_string()
            } else {
                format!("{:.1}", f64::from(*found) / f64::from(*counted))
            };
            format!("{runner}: PRs {prs}, first-time gate pass {rate}, mean findings {mean}")
        })
        .collect();
    if lines.is_empty() {
        "no shipped PRs".to_string()
    } else {
        lines.join("\n")
    }
}

pub fn runners(project: &Project, args: &[String]) -> Result<(), String> {
    if !args.is_empty() {
        return Err(format!("usage: ninox {} runners", project.name));
    }
    println!(
        "{}",
        runners_report(&all_rows(&project.name), &project.name)
    );
    Ok(())
}

pub fn summary(rows: &[Row], project: &str) -> String {
    let mine: Vec<&Row> = rows.iter().filter(|row| row.project == project).collect();
    let counts: Vec<String> = ["dispatch", "review", "ship", "land"]
        .iter()
        .map(|event| {
            let count = mine.iter().filter(|row| row.event == *event).count();
            format!("{event} {count}")
        })
        .collect();
    let latest = mine
        .iter()
        .rev()
        .find_map(|row| row.harness_version.as_deref())
        .unwrap_or("none");
    format!("{}, latest harness_version {latest}", counts.join(", "))
}

pub fn read_rows(path: &Path) -> Vec<Row> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

pub fn append(path: &Path, row: &Row) -> Result<(), String> {
    let mut line = serde_json::to_string(row).map_err(|error| error.to_string())?;
    line.push('\n');
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    file.write_all(line.as_bytes())
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

pub fn new_row(
    project: &Project,
    event: &str,
    ticket: Option<&str>,
    pr: Option<u32>,
    head: Option<&str>,
) -> Row {
    let runner = if event == "review" {
        project.verifier_runner.name()
    } else {
        runner_for(project, ticket, &all_rows(&project.name))
    };
    Row {
        ts: now(),
        project: project.name.clone(),
        event: event.to_string(),
        ticket: ticket.map(str::to_string),
        pr,
        head: head.map(|head| head.trim().to_string()),
        harness_version: harness_version(),
        risk_class: None,
        runner: runner.to_string(),
        model: std::env::var("NINOX_MODEL").ok().filter(|m| !m.is_empty()),
        // Token counts come from Claude transcripts; other runners record null.
        tokens: ticket
            .filter(|_| runner == "claude" || event == "review")
            .and_then(crate::tokens::ticket_usage),
        gates: None,
        source: "live".to_string(),
        finding: None,
        lead_changed_commits: None,
        findings: None,
    }
}

/// The runner dispatch recorded for the ticket, else the project's configured one.
pub fn runner_for(project: &Project, ticket: Option<&str>, rows: &[Row]) -> &'static str {
    let dispatched = rows
        .iter()
        .rev()
        .find(|row| row.event == "dispatch" && ticket.is_some() && row.ticket.as_deref() == ticket)
        .and_then(|row| Runner::parse(&row.runner).ok());
    dispatched.unwrap_or(project.builder_runner).name()
}

pub fn record(row: &Row) {
    if let Err(error) = append(&live_path(&row.project), row) {
        eprintln!("warning: ledger row not written: {error}");
    }
}

pub fn shipped_head(project: &Project, pr: u32) -> Option<String> {
    all_rows(&project.name)
        .into_iter()
        .rev()
        .find(|row| row.event == "ship" && row.project == project.name && row.pr == Some(pr))
        .and_then(|row| row.head)
}

fn now() -> String {
    let outcome = run::capture("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"], &ninox_root());
    outcome.map_or_else(|_| String::new(), |out| out.output.trim().to_string())
}

fn harness_version() -> Option<String> {
    let root = ninox_root();
    let hash = harness_hash(&root).ok()?;
    let sha = git(&root, &["rev-parse", "--short", "HEAD"]).ok()?;
    Some(format!("{hash}-{}", sha.trim()))
}

pub fn harness_hash(root: &Path) -> Result<String, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(root.join("agents"))
        .map_err(|error| error.to_string())?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    files.sort();
    files.push(root.join("learn").join("rules.md"));
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for file in files {
        let bytes = std::fs::read(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        for byte in bytes.iter().chain(&[0]) {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    Ok(format!("{hash:016x}")[..10].to_string())
}

pub fn risk_class(ship: &Ship, paths: &[&str]) -> Option<String> {
    if paths.is_empty() {
        return None;
    }
    let under = |path: &str, prefix: &str| path.starts_with(prefix);
    let class = if paths.iter().all(|path| under(path, &ship.uncounted_prefix)) {
        "golden_only"
    } else if paths.iter().all(|path| {
        under(path, &ship.uncounted_prefix)
            || path.ends_with(".md")
            || ship
                .wording_prefixes
                .iter()
                .any(|prefix| under(path, prefix))
    }) {
        "hints_docs_parser_wording"
    } else {
        "checker_emitter_runtime"
    };
    Some(class.to_string())
}

pub fn risk_of_diff(project: &Project, head: &str) -> Option<String> {
    let range = format!("{}...{}", project.base, head.trim());
    let listed = git(&project.path, &["diff", "--name-only", &range]).ok()?;
    risk_class(&project.ship, &listed.lines().collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ship() -> Ship {
        Ship {
            line_limit: 600,
            uncounted_prefix: "t/cases/".to_string(),
            wording_prefixes: vec!["std/".to_string(), "c/parser".to_string()],
            commit_scopes: Vec::new(),
            branch_format: String::new(),
            gates: Vec::new(),
            pr_body: String::new(),
            footer: None,
        }
    }

    fn row(event: &str) -> Row {
        Row {
            ts: "2026-11-23T00:00:00Z".to_string(),
            project: "ruru".to_string(),
            event: event.to_string(),
            ticket: Some("RUR-1".to_string()),
            pr: Some(3),
            head: None,
            harness_version: None,
            risk_class: None,
            runner: "claude".to_string(),
            model: None,
            tokens: Some(Tokens {
                input: 1,
                cache_read: 2,
                cache_write: 3,
                output: 4,
            }),
            gates: Some(BTreeMap::from([("check".to_string(), "pass".to_string())])),
            source: "live".to_string(),
            finding: None,
            lead_changed_commits: Some(2),
            findings: None,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ninox-ledger-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_shared_folder_gives_every_machines_rows_in_time_order() {
        let dir = scratch("shared");
        let at = |ts: &str, event: &str| Row {
            ts: ts.to_string(),
            ..row(event)
        };
        append(&dir.join("a.jsonl"), &at("2026-12-29T02:00:00Z", "land")).unwrap();
        append(&dir.join("b.jsonl"), &at("2026-12-29T01:00:00Z", "ship")).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let events: Vec<String> = read_dir_rows(&dir).into_iter().map(|r| r.event).collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(events, ["ship", "land"]);
    }

    #[test]
    fn the_harness_version_changes_when_a_rules_line_changes() {
        let root = scratch("harness");
        std::fs::create_dir_all(root.join("agents")).unwrap();
        std::fs::create_dir_all(root.join("learn")).unwrap();
        std::fs::write(root.join("agents/builder.md"), "brief").unwrap();
        std::fs::write(root.join("learn/rules.md"), "Rule: a\nRule: b\n").unwrap();
        let before = harness_hash(&root).unwrap();
        assert_eq!(before, harness_hash(&root).unwrap());
        std::fs::write(root.join("learn/rules.md"), "Rule: a\nRule: c\n").unwrap();
        let after = harness_hash(&root).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert_ne!(before, after);
    }

    #[test]
    fn risk_classes_follow_the_changed_paths() {
        let ship = ship();
        let class = |paths: &[&str]| risk_class(&ship, paths).unwrap();
        assert_eq!(
            class(&["t/cases/a.rur", "t/cases/a.expected"]),
            "golden_only"
        );
        assert_eq!(
            class(&["std/list.rur", "README.md", "t/cases/a.expected"]),
            "hints_docs_parser_wording"
        );
        assert_eq!(
            class(&["c/parser/x.rs", "c/emit_c/y.rs"]),
            "checker_emitter_runtime"
        );
        assert_eq!(risk_class(&ship, &[]), None);
    }

    #[test]
    fn a_row_survives_a_round_trip_with_nulls_kept() {
        let original = row("land");
        let text = serde_json::to_string(&original).unwrap();
        assert!(text.contains("\"head\":null") && !text.contains("finding"));
        assert_eq!(serde_json::from_str::<Row>(&text).unwrap(), original);
    }

    #[test]
    fn the_baseline_and_the_live_rows_are_read_together_and_live_rows_go_to_the_cache() {
        let dir = scratch("both");
        let baseline = dir.join("baseline.jsonl");
        let live = dir.join("cache/ruru/ledger.jsonl");
        append(&baseline, &row("ship")).unwrap();
        append(&live, &row("land")).unwrap();
        let rows = read_all(&baseline, &live);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| row.event.as_str())
                .collect::<Vec<_>>(),
            ["ship", "land"]
        );
        assert!(live_path("ruru").ends_with(".cache/ninox/ruru/ledger.jsonl"));
        assert!(!live_path("ruru").starts_with(ninox_root()));
    }

    #[test]
    fn appending_never_rewrites_earlier_lines() {
        let dir = scratch("append");
        let file = dir.join("ledger.jsonl");
        append(&file, &row("ship")).unwrap();
        let first = std::fs::read_to_string(&file).unwrap();
        append(&file, &row("land")).unwrap();
        let both = std::fs::read_to_string(&file).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(both.starts_with(&first) && both.lines().count() == 2);
    }

    #[test]
    fn the_summary_counts_events_and_names_the_latest_harness() {
        let mut old = row("ship");
        old.harness_version = Some("aaa-1".to_string());
        let mut new = row("ship");
        new.harness_version = Some("bbb-2".to_string());
        let summary = summary(&[old, new, row("land")], "ruru");
        assert_eq!(
            summary,
            "dispatch 0, review 0, ship 2, land 1, latest harness_version bbb-2"
        );
    }

    #[test]
    fn a_ticket_keeps_the_runner_its_dispatch_row_recorded() {
        let project = crate::config::load("ruru").unwrap();
        let mut codex = row("dispatch");
        codex.runner = "codex".to_string();
        codex.tokens = None;
        let rows = [codex.clone(), row("dispatch")];
        assert_eq!(runner_for(&project, Some("RUR-2"), &rows), "claude");
        assert_eq!(runner_for(&project, Some("RUR-1"), &rows[..1]), "codex");
        assert_eq!(runner_for(&project, None, &rows), "claude");
        let text = serde_json::to_string(&codex).unwrap();
        assert!(text.contains("\"runner\":\"codex\"") && text.contains("\"tokens\":null"));
        assert_eq!(serde_json::from_str::<Row>(&text).unwrap(), codex);
    }

    #[test]
    fn the_runner_report_counts_prs_first_pass_and_findings_per_runner() {
        let mut rows = Vec::new();
        let mut add = |event: &str, runner: &str, pr: u32, gate: &str, findings: Option<u32>| {
            let mut next = row(event);
            next.runner = runner.to_string();
            next.pr = Some(pr);
            next.gates = Some(BTreeMap::from([("check".to_string(), gate.to_string())]));
            next.findings = findings;
            rows.push(next);
        };
        add("ship", "codex", 1, "pass", None);
        add("review", "claude", 1, "fail", Some(2));
        add("review", "claude", 1, "pass", Some(0));
        add("ship", "codex", 2, "pass", None);
        add("review", "claude", 2, "pass", None);
        add("ship", "claude", 3, "pass", None);
        assert_eq!(
            runners_report(&rows, "ruru"),
            "claude: PRs 1, first-time gate pass 0%, mean findings n/a\n\
             codex: PRs 2, first-time gate pass 50%, mean findings 0.0"
        );
        assert_eq!(runners_report(&[], "ruru"), "no shipped PRs");
    }
}
