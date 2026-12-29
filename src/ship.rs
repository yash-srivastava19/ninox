use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::config::{Project, Ship};
use crate::forge;
use crate::ledger;
use crate::run;

const TYPES: &[&str] = &[
    "feat", "fix", "perf", "refactor", "test", "ci", "build", "chore", "docs",
];
const SLUG_WORDS: usize = 6;
const TEXT: &str = "--text";

pub fn run(project: &Project, args: &[String]) -> Result<(), String> {
    let prefix = &project.tracker.key_prefix;
    let (args, text_file) = split_text(args)?;
    let (issue, subject) = match args.as_slice() {
        [issue, subject] => (Some(issue), subject),
        [subject] => (None, subject),
        _ => {
            return Err(format!(
                "usage: ninox {} ship [{prefix}-n] \"type(scope): message\" [{TEXT} FILE]",
                project.name
            ));
        }
    };
    let number = issue.map(|id| issue_number(prefix, id)).transpose()?;
    let ship = &project.ship;
    validate_subject(&ship.commit_scopes, subject)?;
    let title = titled(subject, issue.map(String::as_str));

    let root = project.path.as_path();
    refuse_main_checkout(crate::git::is_linked_worktree(root)?, root)?;
    let text = text_file.map(|file| read_text(root, &file)).transpose()?;
    let branch = current_branch(root)?;
    let main = project.base.rsplit('/').next().unwrap_or("main");
    let target = if branch == main {
        branch_name(ship, number, subject)
    } else {
        branch.clone()
    };

    refuse_bad_commit_subjects(
        &ship.commit_scopes,
        &git(
            root,
            &[
                "log",
                "--no-merges",
                "--format=%s",
                &format!("{}..HEAD", project.base),
            ],
        )?,
    )?;
    refuse_strays(&stray_paths(root)?)?;
    refuse_oversized(ship.line_limit, diff_size(project)?)?;

    let report = gates(project)?;
    if !report.is_empty() {
        return Err(format!("not shipped, a gate fails\n{}", report.join("\n")));
    }
    println!("checked");
    if branch == main {
        git(root, &["switch", "-c", &target])?;
    }
    git(root, &["add", "-A"])?;
    let staged = !git(root, &["diff", "--cached", "--name-only"])?
        .trim()
        .is_empty();
    refuse_nothing_to_ship(staged, commits_ahead(root, &project.base)?)?;
    if staged {
        git(root, &["commit", "-q", "-m", &title])?;
        println!("committed");
    }
    git(root, &["push", "-q", "-u", "origin", &target])?;
    println!("pushed {target}");

    let mut text_body = body(
        ship,
        issue.map_or("none", |id| id.as_str()),
        text.as_deref().unwrap_or_default(),
    );
    let footer = ship
        .footer
        .as_ref()
        .filter(|footer| std::env::var_os(&footer.env).is_some());
    if let Some(footer) = footer {
        text_body = with_footer(&text_body, &footer.text);
    }
    let url = match forge::pr_url(project, &target)? {
        Some(url) => {
            if text.is_some() {
                forge::edit_body(project, &url, &text_body)?;
            }
            url
        }
        None => {
            let url = forge::create_pr(project, &target, &title, &text_body)?;
            if footer.is_some() {
                forge::edit_body(project, &url, &text_body)?;
            }
            url
        }
    };
    println!("{url}");
    let head = git(root, &["rev-parse", "HEAD"])?;
    let pr = url.rsplit('/').next().and_then(|last| last.parse().ok());
    let mut row = ledger::new_row(project, "ship", issue.map(String::as_str), pr, Some(&head));
    row.risk_class = ledger::risk_of_diff(project, &head);
    ledger::record(&row);
    Ok(())
}

fn titled(subject: &str, issue: Option<&str>) -> String {
    match issue {
        Some(id) if !subject.trim_end().ends_with(&format!("({id})")) => {
            format!("{subject} ({id})")
        }
        _ => subject.to_string(),
    }
}

fn gates(project: &Project) -> Result<Vec<String>, String> {
    let mut report = Vec::new();
    for name in &project.ship.gates {
        let command = project
            .gates
            .get(name)
            .ok_or_else(|| format!("ship gate `{name}` is not defined under [gates]"))?;
        let (program, args) = command.split_first().ok_or("empty gate command")?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let outcome = run::capture(program, &args, &project.path)?;
        if !outcome.ok {
            report.push(format!("FAIL {name}\n{}", run::salient(&outcome.output)));
        }
    }
    Ok(report)
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let outcome = run::capture("git", args, root)?;
    if outcome.ok {
        Ok(outcome.output)
    } else {
        Err(format!("git {} failed\n{}", args[0], outcome.output))
    }
}

fn commits_ahead(root: &Path, base: &str) -> Result<usize, String> {
    let count = git(root, &["rev-list", "--count", &format!("{base}..HEAD")])?;
    count
        .trim()
        .parse()
        .map_err(|_| format!("could not read the commit count `{}`", count.trim()))
}

fn refuse_nothing_to_ship(staged: bool, ahead: usize) -> Result<(), String> {
    if staged || ahead > 0 {
        Ok(())
    } else {
        Err("not shipped, no changes and no commits ahead of the base".to_string())
    }
}

fn refuse_main_checkout(linked: bool, root: &Path) -> Result<(), String> {
    if linked {
        Ok(())
    } else {
        Err(format!(
            "not shipped, {} is a main checkout; ship runs only in a worktree, so set NINOX_PATH to one",
            root.display()
        ))
    }
}

pub(crate) fn stray_paths(root: &Path) -> Result<Vec<String>, String> {
    Ok(strays(&untracked_files(root)?, &tracked_top_level(root)?))
}

fn untracked_files(root: &Path) -> Result<Vec<String>, String> {
    let listed = git(root, &["ls-files", "--others", "--exclude-standard"])?;
    Ok(listed.lines().map(str::to_string).collect())
}

fn tracked_top_level(root: &Path) -> Result<Vec<String>, String> {
    let listed = git(root, &["ls-tree", "--name-only", "HEAD"])?;
    Ok(listed.lines().map(str::to_string).collect())
}

fn strays(untracked: &[String], tracked_top_level: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for file in untracked {
        let top = file.split('/').next().unwrap_or(file);
        if !tracked_top_level.iter().any(|name| name == top) && !found.iter().any(|f| f == top) {
            found.push(top.to_string());
        }
    }
    found
}

fn refuse_strays(strays: &[String]) -> Result<(), String> {
    if strays.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "not shipped, untracked outside the source folders: {}",
            strays.join(", ")
        ))
    }
}

fn diff_size(project: &Project) -> Result<usize, String> {
    let root = project.path.as_path();
    let fork = git(root, &["merge-base", "HEAD", &project.base])?;
    let mut diff = git(
        root,
        &[
            "diff",
            "-U0",
            "--no-renames",
            "--no-color",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            fork.trim(),
        ],
    )?;
    for file in git(root, &["ls-files", "--others", "--exclude-standard"])?.lines() {
        let bytes = std::fs::read(root.join(file))
            .map_err(|error| format!("could not read {file}: {error}"))?;
        diff.push_str(&format!("diff --git a/{file} b/{file}\n@@ -0,0 @@\n"));
        for line in String::from_utf8_lossy(&bytes).lines() {
            diff.push_str(&format!("+{line}\n"));
        }
    }
    Ok(counted_lines(&project.ship.uncounted_prefix, &diff))
}

struct Run {
    removed: bool,
    lines: Vec<String>,
}

fn runs(uncounted_prefix: &str, diff: &str) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut counted = false;
    let mut in_hunk = false;
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            let file = rest.rsplit_once(" b/").map_or(rest, |(_, file)| file);
            counted = !file.starts_with(uncounted_prefix);
            in_hunk = false;
        } else if line.starts_with("@@") {
            in_hunk = true;
            runs.push(Run {
                removed: false,
                lines: Vec::new(),
            });
        } else if in_hunk && counted {
            let removed = match line.chars().next() {
                Some('-') => true,
                Some('+') => false,
                _ => continue,
            };
            let text = line[1..].trim().to_string();
            match runs.last_mut() {
                Some(run) if run.removed == removed && !run.lines.is_empty() => {
                    run.lines.push(text)
                }
                _ => runs.push(Run {
                    removed,
                    lines: vec![text],
                }),
            }
        }
    }
    runs
}

fn is_trivial(line: &str) -> bool {
    line.chars()
        .all(|c| matches!(c, '{' | '}' | '(' | ')' | '[' | ']' | ',' | ';'))
}

fn texts(runs: &[Run], removed: bool) -> HashSet<&str> {
    runs.iter()
        .filter(|run| run.removed == removed)
        .flat_map(|run| &run.lines)
        .map(String::as_str)
        .filter(|line| !is_trivial(line))
        .collect()
}

fn counted_lines(uncounted_prefix: &str, diff: &str) -> usize {
    let runs = runs(uncounted_prefix, diff);
    let (removed_texts, added_texts) = (texts(&runs, true), texts(&runs, false));
    let mut removed: HashMap<&str, usize> = HashMap::new();
    let mut added: HashMap<&str, usize> = HashMap::new();
    for run in &runs {
        let opposite = if run.removed {
            &added_texts
        } else {
            &removed_texts
        };
        let moved_run = run
            .lines
            .iter()
            .any(|line| !is_trivial(line) && opposite.contains(line.as_str()));
        let side = if run.removed {
            &mut removed
        } else {
            &mut added
        };
        for line in &run.lines {
            if !is_trivial(line) || moved_run {
                *side.entry(line).or_default() += 1;
            }
        }
    }
    let moved: usize = removed
        .iter()
        .map(|(line, count)| (*count).min(added.get(line).copied().unwrap_or(0)))
        .sum();
    let total: usize = runs.iter().map(|run| run.lines.len()).sum();
    total - 2 * moved
}

fn refuse_oversized(limit: usize, lines: usize) -> Result<(), String> {
    if lines > limit {
        Err(format!(
            "not shipped, diff is {lines} lines against a limit of {limit}, split the issue"
        ))
    } else {
        Ok(())
    }
}

fn current_branch(root: &Path) -> Result<String, String> {
    Ok(git(root, &["branch", "--show-current"])?.trim().to_string())
}

pub fn issue_number(prefix: &str, issue: &str) -> Result<u32, String> {
    issue
        .strip_prefix(&format!("{prefix}-"))
        .and_then(|digits| digits.parse().ok())
        .ok_or_else(|| format!("`{issue}` is not an issue id like {prefix}-160"))
}

fn refuse_bad_commit_subjects(scopes: &[String], subjects: &str) -> Result<(), String> {
    let bad: Vec<String> = subjects
        .lines()
        .filter_map(|subject| validate_subject(scopes, subject).err())
        .collect();
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "not shipped, a commit on the branch fails the commit rule that CI runs, reword it\n{}",
            bad.join("\n")
        ))
    }
}

pub fn validate_subject(scopes: &[String], subject: &str) -> Result<(), String> {
    let invalid = || {
        format!(
            "`{subject}` is not type(scope): message, with type in {TYPES:?} and scope in {scopes:?}"
        )
    };
    let (head, message) = subject.split_once(": ").ok_or_else(invalid)?;
    let head = head.strip_suffix('!').unwrap_or(head);
    let (kind, scope) = match head.split_once('(') {
        Some((kind, scope)) => (kind, Some(scope.strip_suffix(')').ok_or_else(invalid)?)),
        None => (head, None),
    };
    let known = TYPES.contains(&kind)
        && scope.is_none_or(|scope| scopes.iter().any(|known| known == scope));
    if known && !message.trim().is_empty() {
        Ok(())
    } else {
        Err(invalid())
    }
}

pub fn branch_name(ship: &Ship, number: Option<u32>, subject: &str) -> String {
    let message = subject
        .split_once(": ")
        .map_or(subject, |(_, message)| message);
    let words: Vec<String> = message
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .take(SLUG_WORDS)
        .map(str::to_lowercase)
        .collect();
    let slug = words.join("-");
    match number {
        Some(number) => ship
            .branch_format
            .replace("{n}", &number.to_string())
            .replace("{slug}", &slug),
        None => slug,
    }
}

fn body(ship: &Ship, issue: &str, text: &str) -> String {
    let template = ship.pr_body.replace("{issue}", issue);
    match text.trim() {
        "" => template.replace("{text}\n\n", ""),
        text => template.replace("{text}", text),
    }
}

fn with_footer(body: &str, footer: &str) -> String {
    let (body, footer) = (body.trim_end(), footer.trim());
    if body.ends_with(footer) {
        format!("{body}\n")
    } else {
        format!("{body}\n\n{footer}\n")
    }
}

pub(crate) fn split_text(args: &[String]) -> Result<(Vec<String>, Option<PathBuf>), String> {
    let Some(flag) = args.iter().position(|arg| arg == TEXT) else {
        return Ok((args.to_vec(), None));
    };
    let file = args
        .get(flag + 1)
        .ok_or_else(|| format!("{TEXT} needs a file"))?;
    let rest = [&args[..flag], &args[flag + 2..]].concat();
    Ok((rest, Some(PathBuf::from(file))))
}

fn read_text(root: &Path, file: &Path) -> Result<String, String> {
    let shown = file.display();
    let unreadable = |error| format!("not shipped, can't read {shown}: {error}");
    let file = file.canonicalize().map_err(unreadable)?;
    let root = root.canonicalize().map_err(unreadable)?;
    if file.starts_with(root) {
        return Err(format!(
            "not shipped, {shown} is inside the worktree and would be committed; keep it outside"
        ));
    }
    let text = std::fs::read_to_string(&file).map_err(unreadable)?;
    if text.trim().is_empty() {
        return Err(format!("not shipped, {shown} is empty"));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::{body, read_text, split_text, titled, with_footer};
    use super::{
        branch_name, counted_lines, issue_number, refuse_bad_commit_subjects, refuse_main_checkout,
        refuse_nothing_to_ship, refuse_oversized, refuse_strays, strays, validate_subject,
    };
    use crate::config::Ship;

    const LIMIT: usize = 600;

    #[test]
    fn ship_refuses_a_main_checkout() {
        let root = std::path::Path::new("/r/ruru");
        assert!(refuse_main_checkout(true, root).is_ok());
        let refused = refuse_main_checkout(false, root).unwrap_err();
        assert!(refused.contains("/r/ruru") && refused.contains("worktree"));
    }
    const CASES: &str = "compiler/tests/cases/";

    #[test]
    fn every_commit_on_the_branch_must_pass_the_commit_rule() {
        let log = "feat(check): fine\nfix(cli): also fine\n";
        assert!(refuse_bad_commit_subjects(&scopes(), log).is_ok());
        let log = "feat(check): fine\nfeat(diagnostics): wrong scope\nwip: no\n";
        let error = refuse_bad_commit_subjects(&scopes(), log).unwrap_err();
        assert!(error.contains("feat(diagnostics): wrong scope"), "{error}");
        assert!(error.contains("wip: no"), "{error}");
        assert!(!error.contains("feat(check): fine"), "{error}");
    }

    fn scopes() -> Vec<String> {
        [
            "lexer", "parser", "check", "emit", "runtime", "stdlib", "cli", "editors", "ci",
        ]
        .map(String::from)
        .to_vec()
    }

    fn ship() -> Ship {
        Ship {
            line_limit: LIMIT,
            wording_prefixes: Vec::new(),
            uncounted_prefix: CASES.to_string(),
            commit_scopes: scopes(),
            branch_format: "rur-{n}-{slug}".to_string(),
            gates: vec!["check".to_string()],
            pr_body: String::new(),
            footer: None,
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn a_stray_untracked_file_stops_ship_in_one_line() {
        let tracked = names(&["compiler", "xtask", "README.md"]);
        let found = strays(&names(&[".openidea/plan.md", "compiler/new.rs"]), &tracked);
        let message = refuse_strays(&found).unwrap_err();
        assert!(message.contains(".openidea"), "{message}");
        assert!(!message.contains("compiler"), "{message}");
        assert_eq!(message.lines().count(), 1);
    }

    #[test]
    fn an_untracked_file_in_a_tracked_folder_is_allowed() {
        let tracked = names(&["compiler", "xtask"]);
        let found = strays(&names(&["compiler/src/new.rs", "xtask/a.rs"]), &tracked);
        assert_eq!(refuse_strays(&found), Ok(()));
    }

    #[test]
    fn accepts_what_ci_accepts() {
        for ok in [
            "feat: add x",
            "fix(parser): y",
            "refactor(cli)!: z",
            "chore: w",
        ] {
            assert!(validate_subject(&scopes(), ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn rejects_what_ci_rejects() {
        for bad in [
            "add x",
            "feat:no space",
            "feat(docs): y",
            "wip: y",
            "feat(cli: y",
            "feat: ",
        ] {
            assert!(validate_subject(&scopes(), bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn names_the_branch_after_the_issue() {
        assert_eq!(
            branch_name(
                &ship(),
                Some(160),
                "feat(cli): add the ./x dev tool, with extras now"
            ),
            "rur-160-add-the-x-dev-tool-with"
        );
    }

    #[test]
    fn the_pr_says_only_what_the_builder_wrote_and_the_real_result() {
        let mut ship = ship();
        ship.pr_body = "Issue: {issue}\n\n{text}\n\nChecks pass.\n".to_string();
        assert_eq!(
            body(&ship, "RUR-7", "## Why\n\nIt broke on {issue}.\n"),
            "Issue: RUR-7\n\n## Why\n\nIt broke on {issue}.\n\nChecks pass.\n"
        );
        assert_eq!(body(&ship, "RUR-7", ""), "Issue: RUR-7\n\nChecks pass.\n");
    }

    #[test]
    fn the_footer_ends_the_body_once() {
        let footer = "---\n_Made here_\n";
        let once = with_footer("## Why\n\nx\n", footer);
        assert_eq!(once, "## Why\n\nx\n\n---\n_Made here_\n");
        assert_eq!(with_footer(&once, footer), once);
    }

    #[test]
    fn the_text_flag_can_stand_anywhere_and_needs_a_file() {
        let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        for given in [
            args(&["RUR-7", "fix: x", "--text", "/t"]),
            args(&["--text", "/t", "RUR-7", "fix: x"]),
        ] {
            let (rest, file) = split_text(&given).unwrap();
            assert_eq!(rest, args(&["RUR-7", "fix: x"]));
            assert_eq!(file.as_deref(), Some(std::path::Path::new("/t")));
        }
        assert_eq!(split_text(&args(&["fix: x"])).unwrap().1, None);
        assert!(split_text(&args(&["fix: x", "--text"])).is_err());
    }

    #[test]
    fn the_text_must_exist_say_something_and_stay_out_of_the_commit() {
        let dir = std::env::temp_dir().join(format!("ninox-text-{}", std::process::id()));
        let root = dir.join("tree");
        std::fs::create_dir_all(&root).unwrap();
        let write = |path: &std::path::Path, text: &str| std::fs::write(path, text).unwrap();
        write(&dir.join("good"), "## Why\n");
        write(&dir.join("empty"), " \n");
        write(&root.join("inside"), "## Why\n");
        assert_eq!(read_text(&root, &dir.join("good")).unwrap(), "## Why\n");
        assert!(
            read_text(&root, &dir.join("empty"))
                .unwrap_err()
                .contains("is empty")
        );
        assert!(
            read_text(&root, &dir.join("missing"))
                .unwrap_err()
                .contains("can't read")
        );
        let inside = read_text(&root, &root.join("../tree/inside")).unwrap_err();
        assert!(inside.contains("inside the worktree"), "{inside}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_title_names_the_issue_once() {
        assert_eq!(titled("feat: a", Some("RUR-1")), "feat: a (RUR-1)");
        assert_eq!(titled("feat: a (RUR-1)", Some("RUR-1")), "feat: a (RUR-1)");
        assert_eq!(
            titled("feat: a (RUR-2)", Some("RUR-1")),
            "feat: a (RUR-2) (RUR-1)"
        );
        assert_eq!(titled("feat: a", None), "feat: a");
    }

    #[test]
    fn parses_issue_ids() {
        assert_eq!(issue_number("RUR", "RUR-160"), Ok(160));
        assert!(issue_number("RUR", "160").is_err());
    }

    fn file_diff(file: &str, hunks: &[&[&str]]) -> String {
        let mut diff = format!("diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n");
        for hunk in hunks {
            diff.push_str("@@ -1 +1 @@\n");
            for line in *hunk {
                diff.push_str(line);
                diff.push('\n');
            }
        }
        diff
    }

    fn additions(file: &str, count: usize) -> String {
        file_diff(file, &[&vec!["+let x = 1;"; count]])
    }

    #[test]
    fn allows_a_diff_under_and_exactly_at_the_limit() {
        for lines in [LIMIT - 1, LIMIT] {
            assert!(
                refuse_oversized(LIMIT, counted_lines(CASES, &additions("src/a.rs", lines)))
                    .is_ok()
            );
        }
    }

    #[test]
    fn refuses_a_diff_over_the_limit_in_one_line() {
        let counted = counted_lines(CASES, &additions("src/a.rs", LIMIT + 1));
        let message = refuse_oversized(LIMIT, counted).unwrap_err();
        assert!(
            message.contains("601") && message.contains("600"),
            "{message}"
        );
        assert_eq!(message.lines().count(), 1);
    }

    #[test]
    fn counts_added_plus_removed() {
        let diff = file_diff("src/a.rs", &[&["-old one", "-old two", "+new"]]);
        assert_eq!(counted_lines(CASES, &diff), 3);
    }

    #[test]
    fn a_new_file_counts_in_full() {
        assert_eq!(counted_lines(CASES, &additions("src/new.rs", 7)), 7);
    }

    #[test]
    fn a_pure_move_counts_nothing() {
        let body = ["fn a() {", "    let x = 1;", "", "    x", "}"];
        let removed: Vec<String> = body.iter().map(|l| format!("-{l}")).collect();
        let added: Vec<String> = body.iter().map(|l| format!("+{l}")).collect();
        let from = file_diff(
            "src/a.rs",
            &[&removed.iter().map(String::as_str).collect::<Vec<_>>()],
        );
        let to = file_diff(
            "src/b.rs",
            &[&added.iter().map(String::as_str).collect::<Vec<_>>()],
        );
        assert_eq!(counted_lines(CASES, &format!("{from}{to}")), 0);
    }

    #[test]
    fn a_move_with_one_edited_line_counts_the_edit() {
        let from = file_diff("src/a.rs", &[&["-fn a() {", "-    let x = 1;", "-}"]]);
        let to = file_diff("src/b.rs", &[&["+fn a() {", "+    let x = 2;", "+}"]]);
        assert_eq!(counted_lines(CASES, &format!("{from}{to}")), 2);
    }

    #[test]
    fn indentation_only_changes_count_nothing() {
        let diff = file_diff("src/a.rs", &[&["-let x = 1;", "+    let x = 1;"]]);
        assert_eq!(counted_lines(CASES, &diff), 0);
    }

    #[test]
    fn a_line_cancels_only_as_often_as_it_is_on_both_sides() {
        let diff = file_diff(
            "src/a.rs",
            &[&["-let x = 1;", "+let x = 1;", "+let x = 1;"]],
        );
        assert_eq!(counted_lines(CASES, &diff), 1);
    }

    #[test]
    fn lone_braces_and_blanks_do_not_hide_a_real_change() {
        let diff = file_diff("src/a.rs", &[&["-}", "-", "+let y = 2;"], &["+}", "+"]]);
        assert_eq!(counted_lines(CASES, &diff), 5);
    }

    #[test]
    fn ignores_files_under_the_test_cases() {
        let diff = format!(
            "{}{}",
            additions("compiler/tests/cases/a.rur", 5000),
            additions("src/a.rs", 4)
        );
        assert_eq!(counted_lines(CASES, &diff), 4);
    }

    #[test]
    fn counts_expected_files_outside_the_test_cases() {
        assert_eq!(counted_lines(CASES, &additions("docs/new.expected", 7)), 7);
    }

    #[test]
    fn a_committed_branch_with_nothing_staged_ships() {
        assert_eq!(refuse_nothing_to_ship(false, 2), Ok(()));
        assert_eq!(refuse_nothing_to_ship(true, 0), Ok(()));
    }

    #[test]
    fn a_branch_with_no_commits_and_no_changes_is_refused() {
        let message = refuse_nothing_to_ship(false, 0).unwrap_err();
        assert!(message.contains("the base"), "{message}");
    }

    #[test]
    fn counts_a_large_untracked_file() {
        let total = counted_lines(CASES, &additions("src/new.rs", LIMIT + 1));
        assert_eq!(total, LIMIT + 1);
        assert!(refuse_oversized(LIMIT, total).is_err());
    }
}
