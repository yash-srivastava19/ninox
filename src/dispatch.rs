use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::config::{Project, Runner};
use crate::git::git;
use crate::issue;
use crate::ledger;
use crate::review::cache_dir;
use crate::ship;

pub fn run(project: &Project, args: &[String]) -> Result<(), String> {
    let (args, issue_file) = ship::split_text(args)?;
    let (id, runner) = parse_args(project, &args)?;
    let id = &id;
    let number = ship::issue_number(&project.tracker.key_prefix, id)?;
    let (title, description) =
        match issue_file {
            Some(file) => issue_text(&std::fs::read_to_string(&file).map_err(|error| {
                format!("not dispatched, can't read {}: {error}", file.display())
            })?)?,
            None => issue::fetch(&project.tracker, id)?,
        };
    let branch = ship::branch_name(&project.ship, Some(number), &title);
    let work = cache_dir(project).join("work");
    std::fs::create_dir_all(&work).map_err(|error| error.to_string())?;
    let tree = work.join(&branch);
    git(&project.path, &["fetch", "-q", "origin"])?;
    git(
        &project.path,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            &branch,
            &tree.to_string_lossy(),
            &project.base,
        ],
    )?;
    let mut prompt = render(project, id, &title, &description, &tree);
    if runner != Runner::Claude {
        prompt.push_str(SANDBOXED_GIT);
    }
    let file = work.join(format!("{branch}.prompt.md"));
    std::fs::write(&file, prompt).map_err(|error| error.to_string())?;
    let head = git(&tree, &["rev-parse", "HEAD"])?;
    let mut row = ledger::new_row(project, "dispatch", Some(id), None, Some(&head));
    row.runner = runner.name().to_string();
    row.tokens = row.tokens.filter(|_| runner == Runner::Claude);
    ledger::record(&row);
    println!("{}\n{}", tree.display(), file.display());
    if runner != Runner::Claude {
        let last = work.join(format!("{branch}.last-message.md"));
        let common = git(
            &tree,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        let writable = [PathBuf::from(common.trim()), cache_dir(project)];
        let model = std::env::var("NINOX_MODEL").ok().filter(|m| !m.is_empty());
        let (program, args, stdin) = match runner {
            Runner::Grok => ("grok", grok_args(&tree, &file, model.as_deref()), None),
            _ => {
                let args = codex_args(&tree, &last, &writable, model.as_deref());
                let prompt = std::fs::read_to_string(&file).map_err(|error| error.to_string())?;
                ("codex", args, Some(prompt))
            }
        };
        let stdout = (runner == Runner::Grok).then_some(last.as_path());
        let ran = run_agent(program, &args, stdin.as_deref(), stdout);
        let tree_arg = [tree.to_string_lossy().into_owned()];
        if let Err(error) = crate::checkpoint::run(project, &tree_arg) {
            println!("{error}");
        }
        ran?;
        println!("{}", last.display());
    }
    Ok(())
}

const SANDBOXED_GIT: &str = "
## Git in this runner

Your sandbox keeps git's own files read-only, so `git fetch`, `git commit` and `ninox checkpoint` fail here. Skip them: the worktree already starts from the latest base, and ninox commits everything you leave in the worktree as a checkpoint when you exit. Read-only git commands (`status`, `diff`, `log`) work. The checkpoint and commit rules above don't apply to you; quote `git status --short` in the handoff instead of `checkpoint --check`.

Heavy commands (`./x check`, `./x fuzz`, `./x sanitize`) take a machine-wide lock and may wait up to an hour while another job runs. Waiting is normal: let the command wait, and never report the wait as a blocker.
";

/// The issue from a file, for a machine with no tracker key: its title, then its description.
fn issue_text(text: &str) -> Result<(String, String), String> {
    let (title, description) = text.trim().split_once('\n').unwrap_or((text.trim(), ""));
    let title = title.trim_start_matches('#').trim();
    if title.is_empty() {
        return Err("not dispatched, the issue file has no title on its first line".to_string());
    }
    Ok((title.to_string(), description.trim().to_string()))
}

fn parse_args(project: &Project, args: &[String]) -> Result<(String, Runner), String> {
    match args {
        [id] => Ok((id.clone(), project.builder_runner)),
        [id, flag, name] if flag == "--runner" => Ok((id.clone(), Runner::parse(name)?)),
        _ => Err(format!(
            "usage: ninox {} dispatch {}-n [--runner claude|codex|grok] [--text FILE]",
            project.name, project.tracker.key_prefix
        )),
    }
}

fn paths(dirs: &[PathBuf]) -> impl Iterator<Item = String> + '_ {
    dirs.iter().map(|dir| dir.to_string_lossy().into_owned())
}

/// `codex exec` writes inside the worktree, the repo's git dir (commits) and the ninox cache
/// (ledger, cargo target) only, with no network. The prompt arrives on stdin.
pub fn codex_args(
    tree: &Path,
    last: &Path,
    writable: &[PathBuf],
    model: Option<&str>,
) -> Vec<String> {
    let mut args = [
        "exec",
        "-C",
        &tree.to_string_lossy(),
        "-s",
        "workspace-write",
    ]
    .map(String::from)
    .to_vec();
    for dir in paths(writable) {
        args.extend(["--add-dir".to_string(), dir]);
    }
    if let Some(model) = model {
        args.extend(["-m".to_string(), model.to_string()]);
    }
    args.extend([
        "--output-last-message".to_string(),
        last.to_string_lossy().into_owned(),
    ]);
    args.push("-".to_string());
    args
}

/// `grok` headless with allow rules, not `--always-approve`: edits only under the worktree,
/// cargo, git (never push), ninox and the project's `./x`; `dontAsk` denies the rest. grok
/// refuses `--add-dir` ("a session works only in its cwd"), so it gets no extra folders; its
/// commits reach the repo's git dir through `Bash(git *)`. The reply on stdout becomes the
/// last message.
pub fn grok_args(tree: &Path, prompt: &Path, model: Option<&str>) -> Vec<String> {
    let tree = tree.to_string_lossy();
    let mut args = [
        "--cwd",
        &tree,
        "--permission-mode",
        "dontAsk",
        "--disable-web-search",
    ]
    .map(String::from)
    .to_vec();
    let allow = [
        format!("Edit({tree}/**)"),
        format!("Write({tree}/**)"),
        "Bash(cargo *)".to_string(),
        "Bash(git *)".to_string(),
        "Bash(ninox *)".to_string(),
        "Bash(./x *)".to_string(),
    ];
    for rule in allow {
        args.extend(["--allow".to_string(), rule]);
    }
    for rule in ["Bash(git push*)", "Bash(sudo*)", "Bash(rm -rf *)"] {
        args.extend(["--deny".to_string(), rule.to_string()]);
    }
    if let Some(model) = model {
        args.extend(["-m".to_string(), model.to_string()]);
    }
    args.extend([
        "--prompt-file".to_string(),
        prompt.to_string_lossy().into_owned(),
    ]);
    args
}

fn run_agent(
    program: &str,
    args: &[String],
    stdin: Option<&str>,
    stdout: Option<&Path>,
) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args);
    if stdin.is_some() {
        command.stdin(Stdio::piped());
    }
    if let Some(file) = stdout {
        let file = std::fs::File::create(file).map_err(|error| error.to_string())?;
        command.stdout(file);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not start `{program}`: {error}"))?;
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        pipe.write_all(text.as_bytes())
            .map_err(|error| error.to_string())?;
    }
    let status = child.wait().map_err(|error| error.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{program}` exited with {status}"))
    }
}

fn render(project: &Project, id: &str, title: &str, description: &str, tree: &Path) -> String {
    let template = include_str!("../agents/builder.md");
    let rules = rule_lines(include_str!("../learn/rules.md"));
    let builder = &project.builder;
    template
        .replace("{issue}", id)
        .replace("{title}", title)
        .replace("{description}", description)
        .replace("{project}", &project.name)
        .replace("{brief}", &builder.brief.to_string_lossy())
        .replace("{max_files}", &builder.max_files.to_string())
        .replace("{max_turns}", &builder.max_turns.to_string())
        .replace("{worktree}", &tree.to_string_lossy())
        .replace("{rules}", &rules)
}

pub fn rule_lines(rules: &str) -> String {
    rules
        .lines()
        .filter_map(|line| line.strip_prefix("Rule: "))
        .map(|rule| format!("- {rule}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::{codex_args, grok_args, render, run_agent};
    use crate::config;
    use std::path::{Path, PathBuf};

    #[test]
    fn the_prompt_names_the_issue_the_limits_and_the_worktree() {
        let project = config::load("ruru").unwrap();
        let prompt = render(&project, "RUR-9", "Do x", "Details", Path::new("/w/rur-9"));
        assert!(prompt.contains("RUR-9: Do x") && prompt.contains("Details"));
        assert!(prompt.contains("at most 25 files") && prompt.contains("/w/rur-9"));
        assert!(!prompt.contains('{'), "{prompt}");
        assert!(prompt.contains("emitted C text") && prompt.contains("checkpoint --check"));
    }

    #[test]
    fn an_issue_file_starts_with_the_title() {
        let read = super::issue_text("# Do x\n\nDetails\n\nMore\n").unwrap();
        assert_eq!(read, ("Do x".to_string(), "Details\n\nMore".to_string()));
        assert_eq!(super::issue_text("Do x").unwrap().1, "");
        assert!(super::issue_text(" \n").is_err());
    }

    #[test]
    fn only_the_rule_lines_reach_the_prompt() {
        let found =
            super::rule_lines("# t\n\n## a\n\nRule: one\nCheck: x\nHappened: y\n\nRule: two\n");
        assert_eq!(found, "- one\n- two");
    }

    #[test]
    fn codex_runs_sandboxed_in_the_worktree_with_the_prompt_on_stdin() {
        let writable = [PathBuf::from("/r/.git"), PathBuf::from("/c")];
        let args = codex_args(Path::new("/w/a"), Path::new("/w/a.md"), &writable, None);
        assert_eq!(
            args.join(" "),
            "exec -C /w/a -s workspace-write --add-dir /r/.git --add-dir /c --output-last-message /w/a.md -"
        );
        let args = codex_args(Path::new("/w"), Path::new("/l"), &[], Some("gpt-x"));
        assert!(
            args.join(" ")
                .contains("-m gpt-x --output-last-message /l -")
        );
        assert!(!args.iter().any(|arg| arg.contains("bypass")));
    }

    #[test]
    fn an_injected_command_gets_the_prompt_and_its_failure_is_reported() {
        let ok = ["-c".to_string(), "grep -q brief".to_string()];
        assert!(run_agent("sh", &ok, Some("the brief"), None).is_ok());
        let error = run_agent("sh", &ok, Some("nothing"), None).unwrap_err();
        assert!(error.contains("exited with"), "{error}");
        let error = run_agent("no-such-codex", &[], None, None).unwrap_err();
        assert!(error.contains("could not start"), "{error}");
    }

    #[test]
    fn grok_gets_allow_rules_for_the_worktree_never_a_blanket_approval() {
        let args = grok_args(Path::new("/w/a"), Path::new("/w/a.prompt.md"), Some("m")).join(" ");
        assert!(args.contains("--permission-mode dontAsk --disable-web-search"));
        assert!(args.contains("--allow Edit(/w/a/**) --allow Write(/w/a/**)"));
        assert!(
            args.contains("--deny Bash(git push*)")
                && args.contains("-m m --prompt-file /w/a.prompt.md")
        );
        assert!(!args.contains("always-approve") && !args.contains("bypass"));
        assert!(!args.contains("--add-dir"));
    }

    #[test]
    fn a_runner_that_prints_its_reply_has_it_written_to_the_last_message_file() {
        let file = std::env::temp_dir().join(format!("ninox-last-{}", std::process::id()));
        let args = ["-c".to_string(), "echo reply".to_string()];
        run_agent("sh", &args, None, Some(&file)).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(text, "reply\n");
    }

    #[test]
    fn the_runner_flag_overrides_the_project_default() {
        let project = config::load("ruru").unwrap();
        let args = |list: &[&str]| {
            let list: Vec<String> = list.iter().map(|a| a.to_string()).collect();
            super::parse_args(&project, &list)
        };
        assert_eq!(args(&["RUR-1"]).unwrap().1, config::Runner::Claude);
        assert_eq!(
            args(&["RUR-1", "--runner", "codex"]).unwrap().1,
            config::Runner::Codex
        );
        assert_eq!(
            args(&["RUR-1", "--runner", "grok"]).unwrap().1,
            config::Runner::Grok
        );
        assert!(args(&["RUR-1", "--runner", "x"]).is_err());
        assert!(args(&["RUR-1", "--runner"]).unwrap_err().contains("usage"));
    }
}
