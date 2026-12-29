use std::path::{Path, PathBuf};

use crate::config::Project;
use crate::forge;
use crate::git::git;
use crate::issue;
use crate::landing::{self, Landing, Refusal};
use crate::ledger;
use crate::pr;
use crate::prune;
use crate::review::{self, Held};
use crate::run;
use crate::unstarted;

const KEEP_OPEN: &str = "--keep-open";
const MERGE_READS: u32 = 3;
const BETWEEN_READS: std::time::Duration = std::time::Duration::from_secs(3);

struct Flags {
    number: u32,
    allowed: Vec<String>,
    keep_open: bool,
    without_ci: bool,
}

pub fn run(project: &Project, args: &[String]) -> Result<(), String> {
    let known: Vec<&str> = project
        .review
        .watch
        .iter()
        .map(|watch| watch.flag.as_str())
        .collect();
    let Flags {
        number,
        allowed,
        keep_open,
        without_ci,
    } = parse_args(project, &known, args)?;

    let first = forge::view_pr(project, number).map_err(refused)?;
    stop_if_not_landable(&first)?;
    let assessment = review::assess(project, number).map_err(refused)?;
    println!("{}", assessment.report);
    let current = forge::view_pr(project, number).map_err(refused)?;
    stop_if_not_landable(&current)?;
    let rollup = &current["statusCheckRollup"];
    if pr::ci_state(rollup) == "pending" {
        rerun_stuck(project, rollup).map_err(refused)?;
    }
    let excused = if without_ci && assessment.failures.is_empty() {
        unstarted::excused(project, &assessment, rollup).map_err(refused)?
    } else {
        Vec::new()
    };
    let current_base = review::fetch_base(project).map_err(refused)?;
    let refusal = landing::refusal(&Landing {
        view: &current,
        required: &project.review.required_checks,
        base: &project.base,
        reviewed_head: &assessment.head,
        tested_base: &assessment.base,
        current_base: &current_base,
        excused: &excused,
    });
    stop_reason(
        &assessment.failures,
        refusal.as_ref(),
        &assessment.held,
        &allowed,
    )?;

    if let Err(error) = forge::squash_merge(project, number, &assessment.title, &assessment.head) {
        if !merged_anyway(&assessment.head, &project.base, || {
            forge::view_pr(project, number)
        }) {
            return Err(refused(error));
        }
        eprintln!("warning: #{number} is merged, though the merge call failed: {error}");
    }
    println!("merged #{number}");
    if !excused.is_empty() {
        println!("landed without CI, {} checks never started", excused.len());
    }
    let mut row = review::row(project, number, &assessment);
    row.event = "land".to_string();
    row.lead_changed_commits = ledger::shipped_head(project, number).and_then(|shipped| {
        forge::commits_after(project, &shipped, &assessment.head)
            .map_err(|error| eprintln!("warning: lead commits not counted: {error}"))
            .ok()
    });
    ledger::record(&row);

    if landing::from_our_repository(&current) {
        clean_up_branch(project, &assessment);
    } else {
        println!(
            "kept {}: the PR isn't known to come from this repository",
            assessment.branch
        );
    }
    let tracker = &project.tracker;
    match issue::in_title(&tracker.key_prefix, &assessment.title) {
        Some(id) if keep_open => println!("{id} stays open"),
        Some(id) if !issue::has_key(tracker) => {
            println!("no tracker key here: move {id} to Done and archive it yourself");
        }
        Some(id) => {
            issue::move_to(tracker, &id, "Done")
                .map_err(|error| format!("merged, but could not move {id} to Done: {error}"))?;
            println!("{id} is Done");
            issue::archive(tracker, &id)
                .map_err(|error| format!("{id} is Done, but archiving it failed: {error}"))?;
            println!("{id} archived");
        }
        None => eprintln!(
            "warning: the title names no {}-n, so no issue was moved",
            tracker.key_prefix
        ),
    }
    Ok(())
}

fn stop_if_not_landable(view: &serde_json::Value) -> Result<(), String> {
    landing::not_landable(view).map_or(Ok(()), |refusal| Err(refusal.to_string()))
}

fn merged_anyway(
    reviewed_head: &str,
    base: &str,
    mut read: impl FnMut() -> Result<serde_json::Value, String>,
) -> bool {
    (0..MERGE_READS).any(|attempt| {
        if attempt > 0 {
            std::thread::sleep(BETWEEN_READS);
        }
        read().is_ok_and(|view| landing::merged_at(&view, reviewed_head, base))
    })
}

fn clean_up_branch(project: &Project, assessment: &review::Assessment) {
    let main = main_checkout(&project.path);
    remove_worktree(&project.path, &assessment.branch);
    let remote = project
        .base
        .split_once('/')
        .map_or("origin", |(remote, _)| remote);
    let merged = forge::MergedBranch {
        name: assessment.branch.clone(),
        head: assessment.head.clone(),
    };
    let _ = git(&main, &["fetch", "-q", "--prune", remote]);
    match prune::finish(&main, remote, &merged, true) {
        Ok(_) => {}
        Err(error) => eprintln!(
            "warning: merged, but could not delete {}: {error}",
            merged.name
        ),
    }
}

fn refused(error: String) -> String {
    if error.starts_with("refused") {
        error
    } else {
        format!("refused, could not land: {error}")
    }
}

fn rerun_stuck(project: &Project, rollup: &serde_json::Value) -> Result<(), String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    for id in forge::stuck_run_ids(rollup, now, forge::STUCK_AFTER_SECS) {
        forge::rerun(project, &id)?;
        println!("ci run {id} was pending for over 15 minutes, reran it once");
    }
    Ok(())
}

fn parse_args(project: &Project, known: &[&str], args: &[String]) -> Result<Flags, String> {
    let usage = || {
        format!(
            "usage: ninox {} land N {}",
            project.name,
            known
                .iter()
                .chain(&[KEEP_OPEN, unstarted::FLAG])
                .map(|flag| format!("[{flag}]"))
                .collect::<Vec<_>>()
                .join(" ")
        )
    };
    let numbers: Vec<&String> = args
        .iter()
        .filter(|arg| {
            ![KEEP_OPEN, unstarted::FLAG].contains(&arg.as_str()) && !known.contains(&arg.as_str())
        })
        .collect();
    let [number] = numbers.as_slice() else {
        return Err(usage());
    };
    Ok(Flags {
        number: number.parse().map_err(|_| usage())?,
        allowed: known
            .iter()
            .filter(|flag| args.iter().any(|arg| arg == **flag))
            .map(|flag| flag.to_string())
            .collect(),
        keep_open: args.iter().any(|arg| arg == KEEP_OPEN),
        without_ci: args.iter().any(|arg| arg == unstarted::FLAG),
    })
}

fn stop_reason(
    failures: &str,
    refusal: Option<&Refusal>,
    held: &[Held],
    allowed: &[String],
) -> Result<(), String> {
    if !failures.is_empty() {
        return Err(failures.to_string());
    }
    if let Some(refusal) = refusal {
        return Err(refusal.to_string());
    }
    if let Some(held) = held.iter().find(|held| !allowed.contains(&held.flag)) {
        return Err(format!(
            "{} changed, rerun with {} if intended\n{}",
            held.name,
            held.flag,
            held.files.join("\n")
        ));
    }
    Ok(())
}

fn main_checkout(path: &Path) -> PathBuf {
    git(
        path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .ok()
    .and_then(|common| Path::new(common.trim()).parent().map(Path::to_path_buf))
    .unwrap_or_else(|| path.to_path_buf())
}

fn remove_worktree(root: &Path, branch: &str) {
    let Ok(listed) = git(root, &["worktree", "list", "--porcelain"]) else {
        return;
    };
    let Some(path) = worktree_for_branch(&listed, branch) else {
        return;
    };
    let location = path.to_string_lossy().into_owned();
    match run::capture("git", &["worktree", "remove", &location], root) {
        Ok(outcome) if outcome.ok => println!("removed worktree {location}"),
        Ok(outcome) => eprintln!(
            "warning: could not remove worktree {location}: {}",
            run::salient(&outcome.output).lines().next().unwrap_or("")
        ),
        Err(error) => eprintln!("warning: could not remove worktree {location}: {error}"),
    }
}

fn worktree_for_branch(porcelain: &str, branch: &str) -> Option<PathBuf> {
    let wanted = format!("branch refs/heads/{branch}");
    porcelain.split("\n\n").skip(1).find_map(|block| {
        let mut lines = block.lines();
        let path = lines.next()?.strip_prefix("worktree ")?;
        (!branch.is_empty() && lines.any(|line| line == wanted)).then(|| PathBuf::from(path))
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Refusal, merged_anyway, refused, stop_reason, worktree_for_branch};
    use crate::review::Held;
    use serde_json::json;

    fn held(flag: &str) -> Vec<Held> {
        vec![Held {
            name: "emit".to_string(),
            flag: flag.to_string(),
            files: vec!["cases/a.expected".to_string()],
        }]
    }

    #[test]
    fn a_failed_gate_stops_with_its_details() {
        let stop = stop_reason("FAIL lint\nboom", None, &[], &[]);
        assert_eq!(stop, Err("FAIL lint\nboom".to_string()));
    }

    #[test]
    fn a_held_change_stops_unless_its_own_flag_is_given() {
        let stop = stop_reason("", None, &held("--goldens-ok"), &[]).unwrap_err();
        assert!(stop.contains("--goldens-ok") && stop.contains("a.expected"));
        let other = ["--run-changes-ok".to_string()];
        assert!(stop_reason("", None, &held("--goldens-ok"), &other).is_err());
        let own = ["--goldens-ok".to_string()];
        assert_eq!(stop_reason("", None, &held("--goldens-ok"), &own), Ok(()));
    }

    #[test]
    fn a_clean_pr_lands() {
        assert_eq!(stop_reason("", None, &[], &[]), Ok(()));
    }

    #[test]
    fn any_other_failure_while_landing_still_says_refused() {
        let error = refused("gh could not merge PR 7\nHead branch was modified".to_string());
        assert!(error.lines().next().unwrap().contains("refused"));
        let own = "refused, changed head: x".to_string();
        assert_eq!(refused(own.clone()), own);
    }

    #[test]
    fn a_merge_seen_on_a_later_read_still_counts() {
        let mut reads = vec![
            Ok(json!({"state": "MERGED", "headRefOid": "aaa", "baseRefName": "main"})),
            Err("gh is down".to_string()),
        ];
        assert!(merged_anyway("aaa", "origin/main", || reads.pop().unwrap()));
    }

    #[test]
    fn a_merge_that_never_shows_up_is_not_assumed() {
        let mut reads = 0;
        assert!(!merged_anyway("aaa", "origin/main", || {
            reads += 1;
            Ok(json!({"state": "OPEN", "headRefOid": "aaa"}))
        }));
        assert_eq!(reads, 3);
    }

    #[test]
    fn a_refusal_stops_with_its_first_line_naming_the_case() {
        let refusal = Refusal::MissingCheck("macos".to_string());
        let stop = stop_reason("", Some(&refusal), &[], &[]).unwrap_err();
        assert_eq!(stop, "refused, missing check: macos");
    }

    #[test]
    fn finds_the_worktree_holding_a_branch() {
        let listed = "worktree /r\nHEAD a\nbranch refs/heads/main\n\nworktree /r/w\nHEAD b\nbranch refs/heads/feat-x\n\nworktree /r/d\nHEAD c\ndetached\n";
        assert_eq!(
            worktree_for_branch(listed, "feat-x").as_deref(),
            Some(Path::new("/r/w"))
        );
        assert_eq!(worktree_for_branch(listed, "feat"), None);
        assert_eq!(worktree_for_branch(listed, ""), None);
    }

    #[test]
    fn skips_the_main_working_tree_even_on_its_branch() {
        let listed = "worktree /r\nHEAD a\nbranch refs/heads/feat-x\n\nworktree /r/w\nHEAD b\nbranch refs/heads/other\n";
        assert_eq!(worktree_for_branch(listed, "feat-x"), None);
    }
}
