use serde_json::Value;

use crate::config::{Project, Unstarted};
use crate::forge;
use crate::pr::{self, CheckState};
use crate::review::Assessment;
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
    let mut excused = Vec::new();
    for (index, name) in failed(rollup) {
        let Some(id) = rollup[index]["detailsUrl"].as_str().and_then(job_id) else {
            continue;
        };
        let job = forge::job(project, id)?;
        if never_ran(&job, &name, &assessment.head)
            && refused_for(&forge::annotations(project, id)?, &rule.message)
        {
            excused.push(index);
        }
    }
    if excused.is_empty() {
        return Ok(excused);
    }
    let held = held_back(rule, &assessment.touched);
    if !held.is_empty() {
        return Err(format!(
            "refused, needs CI: these files may behave differently elsewhere\n{}",
            held.join("\n")
        ));
    }
    ship::validate_subject(&project.ship.commit_scopes, &assessment.title)
        .map_err(|error| format!("refused, bad title: {error}"))?;
    Ok(excused)
}

fn failed(rollup: &Value) -> Vec<(usize, String)> {
    pr::checks(rollup)
        .into_iter()
        .enumerate()
        .filter(|(_, (_, state))| *state == CheckState::Failed)
        .map(|(index, (name, _))| (index, name))
        .collect()
}

fn job_id(url: &str) -> Option<&str> {
    let id = url.split_once("/actions/runs/")?.1.split_once("/job/")?.1;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_digit())).then_some(id)
}

fn never_ran(job: &Value, name: &str, head: &str) -> bool {
    job["name"] == name
        && job["head_sha"] == head
        && job["conclusion"] == "failure"
        && job["runner_id"] == 0
        && job["steps"].as_array().is_some_and(Vec::is_empty)
}

fn refused_for(annotations: &Value, message: &str) -> bool {
    annotations.as_array().is_some_and(|notes| {
        notes
            .iter()
            .filter(|note| note["annotation_level"] == "failure")
            .map(|note| note["message"].as_str().unwrap_or_default())
            .collect::<Vec<_>>()
            .as_slice()
            == [message]
    })
}

fn held_back<'a>(rule: &Unstarted, touched: &'a [String]) -> Vec<&'a str> {
    let starts = |file: &str, prefixes: &[String]| {
        prefixes
            .iter()
            .any(|prefix| file.starts_with(prefix.as_str()))
    };
    touched
        .iter()
        .map(String::as_str)
        .filter(|file| !starts(file, &rule.safe_paths) || starts(file, &rule.held_paths))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{failed, held_back, job_id, never_ran, refused_for};
    use crate::config::{self, Unstarted};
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
        let check = |name: &str, conclusion: &str| json!({"name": name, "status": "COMPLETED", "conclusion": conclusion});
        let rollup = json!([
            check("a", "SUCCESS"),
            check("b", "FAILURE"),
            check("c", "CANCELLED"),
            check("d", "TIMED_OUT"),
            {"name": "e", "status": "QUEUED", "conclusion": ""}
        ]);
        assert_eq!(failed(&rollup), [(1, "b".to_string())]);
    }

    #[test]
    fn a_job_id_comes_only_from_an_actions_url() {
        let base = "https://github.com/o/r/actions/runs/1/job/";
        assert_eq!(job_id(&format!("{base}23")), Some("23"));
        for url in [
            base.to_string(),
            format!("{base}2x"),
            "https://ci.example.com/job/2".to_string(),
        ] {
            assert_eq!(job_id(&url), None, "{url}");
        }
    }

    #[test]
    fn a_file_is_held_unless_it_is_safe_and_not_held() {
        let rule = Unstarted {
            message: MESSAGE.to_string(),
            safe_paths: vec!["src/".to_string(), "cases/".to_string()],
            held_paths: vec!["cases/net_".to_string()],
        };
        let touched = [
            "src/a",
            "cases/b",
            "cases/net_c",
            "runtime/d",
            "\"src/\\303\"",
        ];
        let touched = touched.map(str::to_string);
        assert_eq!(
            held_back(&rule, &touched),
            ["cases/net_c", "runtime/d", "\"src/\\303\""]
        );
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
            "compiler/tests/cases/net_read_line_ends.rur",
            "compiler/tests/cases/files_entries.rur",
            ".github/workflows/ci.yml",
            "Cargo.lock",
            "x",
            "README.md",
        ] {
            assert_eq!(held_back(&rule, &[held.to_string()]), [held]);
        }
        let safe = "compiler/src/check/classes/growth.rs".to_string();
        assert!(held_back(&rule, &[safe]).is_empty());
    }
}
