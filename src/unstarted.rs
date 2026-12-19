use serde_json::Value;

use crate::config::{HeldContent, Project, Unstarted};
use crate::forge;
use crate::git::git;
use crate::pr::{self, CheckState};
use crate::review::Assessment;
use crate::run;
use crate::ship;

pub const FLAG: &str = "--without-ci";

pub fn excused(
    project: &Project,
    assessment: &Assessment,
    rollup: &Value,
) -> Result<Vec<usize>, String> {
    let Some(rule) = &project.review.unstarted else {
        return Err(format!(
            "refused, {FLAG} needs [review.unstarted] in the project file"
        ));
    };
    let failed = failed(rollup);
    if failed.is_empty() {
        return Ok(Vec::new());
    }
    let runs = forge::check_runs(project, &assessment.head)?;
    let mut excused = Vec::new();
    for (index, name) in failed {
        if every_attempt_was_refused(project, rule, &assessment.head, &runs, &name)? {
            excused.push(index);
        }
    }
    if excused.is_empty() {
        return Ok(excused);
    }
    let held = held_back(project, rule, assessment)?;
    if !held.is_empty() {
        return Err(format!(
            "refused, needs CI: these files may behave differently elsewhere\n{}",
            held.join("\n")
        ));
    }
    let range = format!("{}..{}", assessment.base, assessment.head);
    let subjects = git(
        &project.path,
        &["log", "--no-merges", "--format=%s", &range],
    )?;
    for subject in subjects.lines().chain([assessment.title.as_str()]) {
        ship::validate_subject(&project.ship.commit_scopes, subject)
            .map_err(|error| format!("refused, bad title or commit: {error}"))?;
    }
    Ok(excused)
}

fn failed(rollup: &Value) -> Vec<(usize, String)> {
    pr::checks(rollup)
        .into_iter()
        .enumerate()
        .filter(|(index, (_, state))| {
            *state == CheckState::Failed && rollup[*index]["__typename"] == "CheckRun"
        })
        .map(|(index, (name, _))| (index, name))
        .collect()
}

fn every_attempt_was_refused(
    project: &Project,
    rule: &Unstarted,
    head: &str,
    runs: &[Value],
    name: &str,
) -> Result<bool, String> {
    let ids = attempts(runs, name);
    for id in &ids {
        let Some(id) = id else {
            return Ok(false);
        };
        if !never_ran(&forge::job(project, id)?, name, head)
            || !refused_for(&forge::annotations(project, id)?, &rule.message)
        {
            return Ok(false);
        }
    }
    Ok(!ids.is_empty())
}

fn attempts(runs: &[Value], name: &str) -> Vec<Option<String>> {
    runs.iter()
        .filter(|run| run["name"] == name && run["conclusion"] != "success")
        .map(|run| {
            let ours = run["app"]["slug"] == "github-actions";
            run["id"].as_u64().filter(|_| ours).map(|id| id.to_string())
        })
        .collect()
}

fn never_ran(job: &Value, name: &str, head: &str) -> bool {
    job["name"] == name
        && job["head_sha"] == head
        && job["conclusion"] == "failure"
        && job["runner_id"] == 0
        && job["steps"].as_array().is_some_and(Vec::is_empty)
}

fn refused_for(annotations: &Value, message: &str) -> bool {
    let Some(notes) = annotations.as_array() else {
        return false;
    };
    let counts = |note: &&Value| {
        note["annotation_level"] != "notice" && note["annotation_level"] != "warning"
    };
    let serious: Vec<&Value> = notes.iter().filter(counts).collect();
    matches!(serious.as_slice(), [note] if note["annotation_level"] == "failure" && note["message"] == message)
}

fn held_back(
    project: &Project,
    rule: &Unstarted,
    assessment: &Assessment,
) -> Result<Vec<String>, String> {
    let root = &project.path;
    let mut prefixes = rule.held_paths.clone();
    if let Some(content) = &rule.held_content {
        for commit in [&assessment.base, &assessment.head] {
            for file in matching(project, content, commit)? {
                prefixes.extend(relatives(&file, &rule.safe_paths));
            }
        }
    }
    let mut listed = String::new();
    for commit in [&assessment.base, &assessment.head] {
        listed.push_str(&git(root, &["ls-tree", "-r", commit])?);
    }
    let tree: Vec<(&str, &str)> = listed
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(entry, file)| (entry.split(' ').next().unwrap_or_default(), file))
        .collect();
    Ok(assessment
        .touched
        .iter()
        .filter(|file| {
            !is_safe(file, &rule.safe_paths)
                || prefixes.iter().any(|prefix| file.starts_with(prefix))
                || !is_plain(file, &tree)
        })
        .cloned()
        .collect())
}

fn matching(project: &Project, content: &HeldContent, commit: &str) -> Result<Vec<String>, String> {
    let args = [
        "grep",
        "--full-name",
        "-lE",
        &content.pattern,
        commit,
        "--",
        &content.files,
    ];
    let found = run::capture("git", &args, &project.path)?;
    if !found.ok && !found.output.trim().is_empty() {
        return Err(format!("could not search {commit}: {}", found.output));
    }
    let start = format!("{commit}:");
    found
        .output
        .lines()
        .map(|line| {
            line.strip_prefix(&start)
                .map(str::to_string)
                .ok_or_else(|| format!("unreadable search result: {line}"))
        })
        .collect()
}

fn is_safe(file: &str, safe: &[String]) -> bool {
    let hidden = file.split('/').any(|part| part.starts_with('.'));
    !hidden
        && safe
            .iter()
            .any(|path| file == path || (path.ends_with('/') && file.starts_with(path.as_str())))
}

fn relatives(file: &str, safe: &[String]) -> Vec<String> {
    let inside = safe
        .iter()
        .filter(|path| path.ends_with('/'))
        .find_map(|path| file.strip_prefix(path.as_str()))
        .unwrap_or(file);
    let first = inside.split('/').next().unwrap_or_default();
    let stem = match first.rsplit_once('.') {
        Some((stem, _)) if first == inside => stem,
        _ => first,
    };
    let name = format!("{}{stem}", &file[..file.len() - inside.len()]);
    vec![format!("{name}."), format!("{name}/")]
}

fn is_plain(file: &str, tree: &[(&str, &str)]) -> bool {
    tree.iter().all(|(mode, other)| {
        if *other == file {
            return ["100644", "100755"].contains(mode);
        }
        let differing = file.split('/').zip(other.split('/')).find(|(a, b)| a != b);
        !differing.is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    })
}

#[cfg(test)]
mod tests {
    use super::{attempts, failed, is_plain, is_safe, matching, never_ran, refused_for, relatives};
    use crate::config::{self, HeldContent};
    use serde_json::{Value, json};

    const MESSAGE: &str = "The job was not started.";

    fn job() -> Value {
        json!({"name": "test", "head_sha": "aaa", "conclusion": "failure",
               "runner_id": 0, "steps": []})
    }

    fn note(level: &str, message: &str) -> Value {
        json!({"annotation_level": level, "message": message})
    }

    #[test]
    fn only_a_job_without_a_machine_or_steps_never_ran() {
        assert!(never_ran(&job(), "test", "aaa"));
        for (key, value) in [
            ("name", json!("build")),
            ("head_sha", json!("bbb")),
            ("conclusion", json!("cancelled")),
            ("runner_id", json!(7)),
            ("runner_id", json!(null)),
            ("steps", json!([{"name": "Set up job"}])),
            ("steps", json!(null)),
        ] {
            let mut other = job();
            other[key] = value;
            assert!(!never_ran(&other, "test", "aaa"), "{key}");
        }
        assert!(!never_ran(&json!({}), "test", "aaa"));
    }

    #[test]
    fn the_only_failure_note_must_be_the_configured_message() {
        let notice = note("notice", "Queues are long today.");
        let refused = note("failure", MESSAGE);
        assert!(refused_for(&json!([refused]), MESSAGE));
        assert!(refused_for(&json!([refused, notice]), MESSAGE));
        for notes in [
            json!([]),
            json!([notice]),
            json!(null),
            json!([note("failure", "The job was not started. Really.")]),
            json!([
                refused,
                note("failure", "Process completed with exit code 1.")
            ]),
        ] {
            assert!(!refused_for(&notes, MESSAGE), "{notes}");
        }
    }

    #[test]
    fn only_a_failed_check_can_be_excused() {
        let check = |name: &str, conclusion: &str| json!({"__typename": "CheckRun", "name": name, "status": "COMPLETED", "conclusion": conclusion});
        let rollup = json!([
            check("a", "SUCCESS"),
            check("b", "FAILURE"),
            check("c", "CANCELLED"),
            check("d", "TIMED_OUT"),
            {"name": "e", "status": "QUEUED", "conclusion": ""}
        ]);
        assert_eq!(failed(&rollup), [(1, "b".to_string())]);
        let status = json!([{"context": "b", "state": "FAILURE"}, {"context": "b", "state": "ERROR"}, {"context": "b", "state": null}]);
        assert!(failed(&status).is_empty());
    }

    #[test]
    fn every_attempt_that_did_not_pass_counts() {
        let run = |id: u64, name: &str, conclusion: Value, app: &str| json!({"id": id, "name": name, "conclusion": conclusion, "app": {"slug": app}});
        let actions = "github-actions";
        let runs = [
            run(1, "test", json!("failure"), actions),
            run(2, "test", json!("failure"), actions),
            run(3, "test", json!("success"), actions),
            run(4, "test", json!(null), actions),
            run(5, "build", json!("failure"), actions),
            run(6, "test", json!("failure"), "other-app"),
        ];
        let ids = ["1", "2", "4"].map(|id| Some(id.to_string()));
        assert_eq!(attempts(&runs, "test")[..3], ids);
        assert_eq!(attempts(&runs, "test")[3], None);
        assert!(attempts(&runs, "lint").is_empty());
    }

    #[test]
    fn a_safe_folder_covers_its_files_and_a_safe_file_only_itself() {
        let safe = ["src/check.rs", "cases/"].map(str::to_string);
        for file in ["src/check.rs", "cases/a.rur", "cases/b/main.rur"] {
            assert!(is_safe(file, &safe), "{file}");
        }
        for file in [
            "src/check.rs.bak",
            "src/check.rs/x",
            "cases/.gitattributes",
            "cases/.x/a",
            "runtime/a",
            "\"cases/\\303\"",
        ] {
            assert!(!is_safe(file, &safe), "{file}");
        }
    }

    #[test]
    fn a_held_file_holds_its_golden_or_its_whole_folder() {
        let safe = ["cases/".to_string()];
        assert_eq!(relatives("cases/a.rur", &safe), ["cases/a.", "cases/a/"]);
        for file in ["cases/b/main.rur", "cases/b/src/deep/main.rur"] {
            assert_eq!(relatives(file, &safe), ["cases/b.", "cases/b/"]);
        }
        assert_eq!(relatives("a.b/c.rur", &safe), ["a.b.", "a.b/"]);
    }

    #[test]
    fn links_and_names_that_differ_only_by_case_are_not_plain() {
        let tree = [
            ("100644", "a.rur"),
            ("120000", "link.rur"),
            ("160000", "module"),
            ("100644", "Two.rur"),
            ("100644", "two.rur"),
            ("100644", "cases/Dir/a.rur"),
            ("100644", "cases/dir/b.rur"),
            ("100644", "cases/Both"),
            ("100644", "cases/both/c.rur"),
        ];
        assert!(is_plain("a.rur", &tree));
        assert!(is_plain("deleted.rur", &tree));
        for file in [
            "link.rur",
            "module",
            "Two.rur",
            "two.rur",
            "cases/Dir/a.rur",
            "cases/dir/new.rur",
            "cases/Both",
            "cases/both/c.rur",
            "A.rur",
        ] {
            assert!(!is_plain(file, &tree), "{file}");
        }
    }

    #[test]
    fn a_search_that_fails_is_an_error_and_no_match_is_not() {
        let mut project = config::load("ruru").unwrap();
        project.path = config::ninox_root();
        let search = |pattern: &str| {
            let content = HeldContent {
                files: "Cargo.toml".to_string(),
                pattern: pattern.to_string(),
            };
            matching(&project, &content, "HEAD")
        };
        assert_eq!(
            search("^name = \"ninox\""),
            Ok(vec!["Cargo.toml".to_string()])
        );
        assert_eq!(search("^no such line"), Ok(Vec::new()));
        assert!(search("(").is_err());
    }

    #[test]
    fn ruru_holds_what_depends_on_the_system() {
        let project = config::load("ruru").unwrap();
        let rule = project.review.unstarted.unwrap();
        for held in [
            "runtime/ruru.h",
            "std/files.rur",
            "compiler/src/system.rs",
            "compiler/src/emit_c/calls.rs",
            "compiler/src/main.rs",
            "compiler/tests/net_reset.rs",
            ".github/workflows/ci.yml",
            "Cargo.lock",
            "x",
            "README.md",
        ] {
            assert!(!is_safe(held, &rule.safe_paths), "{held}");
        }
        assert!(is_safe(
            "compiler/src/check/classes/growth.rs",
            &rule.safe_paths
        ));
        assert!(rule.held_content.is_some());
    }
}
