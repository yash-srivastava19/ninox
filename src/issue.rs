use crate::config::{Project, Tracker};
use serde_json::{Value, json};

const ENDPOINT: &str = "https://api.linear.app/graphql";

pub fn run(project: &Project, args: &[String]) -> Result<(), String> {
    let tracker = &project.tracker;
    let key = api_key(tracker)?;
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["new", title, rest @ ..] if !title.starts_with('-') => create(tracker, &key, title, rest),
        ["comment", id, text] => comment(&key, id, text),
        ["state", id, state] => set_state(&key, id, state),
        ["show", id] => {
            let (title, description) = fetch(tracker, id)?;
            println!("{id} {title}");
            if !description.is_empty() {
                println!("\n{description}");
            }
            Ok(())
        }
        _ => Err(format!(
            "usage: ninox {} issue new <title> [body] [--label name]... | comment {p}-n <text> | state {p}-n <state> | show {p}-n",
            project.name,
            p = tracker.key_prefix
        )),
    }
}

pub fn in_title(prefix: &str, title: &str) -> Option<String> {
    let marker = format!("{prefix}-");
    title.match_indices(&marker).find_map(|(at, _)| {
        let digits: String = title[at + marker.len()..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        (!digits.is_empty()).then(|| format!("{marker}{digits}"))
    })
}

pub fn move_to(tracker: &Tracker, id: &str, state: &str) -> Result<(), String> {
    set_state(&api_key(tracker)?, id, state)
}

pub fn fetch(tracker: &Tracker, id: &str) -> Result<(String, String), String> {
    let found = graphql(
        &api_key(tracker)?,
        "query($id:String!){issue(id:$id){title description}}",
        json!({"id": id}),
    )?;
    if found["issue"].is_null() {
        return Err(format!("no issue {id}"));
    }
    let text = |field: &str| {
        found["issue"][field]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    Ok((text("title"), text("description")))
}

fn create(tracker: &Tracker, key: &str, title: &str, rest: &[&str]) -> Result<(), String> {
    let (body, labels) = split_labels(rest)?;
    let scope = graphql(
        key,
        "query($team:String!,$project:String!){teams(filter:{name:{eq:$team}}){nodes{id}} projects(filter:{name:{eq:$project}}){nodes{id}}}",
        json!({"team": tracker.team, "project": tracker.project}),
    )?;
    let team = first_id(&scope["teams"])?;
    let project = first_id(&scope["projects"])?;
    let mut label_ids = Vec::new();
    for label in labels {
        let found = graphql(
            key,
            "query($name:String!){issueLabels(filter:{name:{eq:$name}}){nodes{id}}}",
            json!({"name": label}),
        )?;
        label_ids.push(
            first_id(&found["issueLabels"]).map_err(|_| format!("no label named `{label}`"))?,
        );
    }
    let input = json!({"teamId": team, "projectId": project, "title": title, "description": body, "labelIds": label_ids});
    let made = graphql(
        key,
        "mutation($input:IssueCreateInput!){issueCreate(input:$input){issue{identifier url}}}",
        json!({"input": input}),
    )?;
    print_issue(&made["issueCreate"]["issue"]);
    Ok(())
}

fn comment(key: &str, id: &str, text: &str) -> Result<(), String> {
    let issue = lookup(key, id)?;
    graphql(
        key,
        "mutation($input:CommentCreateInput!){commentCreate(input:$input){success}}",
        json!({"input": {"issueId": issue["id"], "body": text}}),
    )?;
    print_issue(&issue);
    Ok(())
}

fn set_state(key: &str, id: &str, state: &str) -> Result<(), String> {
    let issue = lookup(key, id)?;
    let wanted = issue["team"]["states"]["nodes"]
        .as_array()
        .and_then(|states| {
            states.iter().find(|s| {
                s["name"]
                    .as_str()
                    .is_some_and(|name| name.eq_ignore_ascii_case(state))
            })
        })
        .ok_or_else(|| format!("no state named `{state}`"))?;
    graphql(
        key,
        "mutation($id:String!,$input:IssueUpdateInput!){issueUpdate(id:$id,input:$input){success}}",
        json!({"id": issue["id"], "input": {"stateId": wanted["id"]}}),
    )?;
    print_issue(&issue);
    Ok(())
}

pub fn archive(tracker: &Tracker, id: &str) -> Result<(), String> {
    let key = api_key(tracker)?;
    let issue = lookup(&key, id)?;
    graphql(
        &key,
        "mutation($id:String!){issueArchive(id:$id){success}}",
        json!({"id": issue["id"]}),
    )?;
    Ok(())
}

fn lookup(key: &str, id: &str) -> Result<Value, String> {
    let found = graphql(
        key,
        "query($id:String!){issue(id:$id){id identifier url team{states{nodes{id name}}}}}",
        json!({"id": id}),
    )?;
    if found["issue"].is_null() {
        Err(format!("no issue {id}"))
    } else {
        Ok(found["issue"].clone())
    }
}

fn print_issue(issue: &Value) {
    println!(
        "{} {}",
        issue["identifier"].as_str().unwrap_or_default(),
        issue["url"].as_str().unwrap_or_default()
    );
}

fn first_id(connection: &Value) -> Result<Value, String> {
    connection["nodes"]
        .get(0)
        .map(|node| node["id"].clone())
        .ok_or_else(|| "not found in Linear".to_string())
}

fn split_labels<'a>(rest: &[&'a str]) -> Result<(&'a str, Vec<&'a str>), String> {
    let mut body = "";
    let mut labels = Vec::new();
    let mut words = rest.iter();
    while let Some(&word) = words.next() {
        if word == "--label" {
            labels.push(*words.next().ok_or("--label needs a name")?);
        } else {
            body = word;
        }
    }
    Ok((body, labels))
}

pub fn has_key(tracker: &Tracker) -> bool {
    api_key(tracker).is_ok()
}

fn api_key(tracker: &Tracker) -> Result<String, String> {
    let set = std::env::var(&tracker.env_var).unwrap_or_default();
    if !set.trim().is_empty() {
        return Ok(set.trim().to_string());
    }
    let home = std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?;
    let path = tracker.env_file.replacen('~', &home, 1);
    let var = &tracker.env_var;
    let text = std::fs::read_to_string(&path)
        .map_err(|_| format!("no Linear key: put {var}=... in {path}"))?;
    parse_key(var, &text).ok_or_else(|| format!("{path} has no {var} line"))
}

fn parse_key(var: &str, text: &str) -> Option<String> {
    let assignment = format!("{var}=");
    text.lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("export ")
                .unwrap_or(line.trim())
                .strip_prefix(assignment.as_str())
        })
        .map(|value| value.trim().trim_matches(['"', '\'']).to_string())
        .find(|value| !value.is_empty())
}

/// The key goes to curl on stdin and the body through a file, so neither shows up in `ps`.
fn graphql(key: &str, query: &str, variables: Value) -> Result<Value, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let body = std::env::temp_dir().join(format!("ninox-linear-{}.json", std::process::id()));
    std::fs::write(
        &body,
        json!({"query": query, "variables": variables}).to_string(),
    )
    .map_err(|error| error.to_string())?;
    let mut curl = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "30",
            "-K",
            "-",
            "-H",
            "Content-Type: application/json",
            "--data-binary",
            &format!("@{}", body.display()),
            ENDPOINT,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not start curl: {error}"))?;
    let mut stdin = curl.stdin.take().ok_or("no stdin for curl")?;
    writeln!(stdin, "header = \"Authorization: {key}\"").map_err(|error| error.to_string())?;
    drop(stdin);
    let output = curl.wait_with_output().map_err(|error| error.to_string())?;
    let _ = std::fs::remove_file(&body);
    if !output.status.success() {
        return Err(format!(
            "Linear request failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let reply: Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("unreadable Linear reply: {error}"))?;
    if let Some(errors) = reply["errors"].as_array() {
        let messages: Vec<&str> = errors
            .iter()
            .filter_map(|e| e["message"].as_str())
            .collect();
        return Err(format!("Linear said: {}", messages.join("; ")));
    }
    Ok(reply["data"].clone())
}

#[cfg(test)]
mod tests {
    use super::{in_title, parse_key, split_labels};

    #[test]
    fn reads_the_key_from_an_env_file() {
        assert_eq!(
            parse_key("LINEAR_API_KEY", "# c\nexport LINEAR_API_KEY=\"lin_abc\"\n").as_deref(),
            Some("lin_abc")
        );
        assert_eq!(parse_key("LINEAR_API_KEY", "OTHER=1\n"), None);
    }

    #[test]
    fn finds_the_issue_in_a_title() {
        assert_eq!(
            in_title("RUR", "feat: add x (RUR-49)").as_deref(),
            Some("RUR-49")
        );
        assert_eq!(
            in_title("RUR", "feat: RUR- later RUR-7!").as_deref(),
            Some("RUR-7")
        );
        assert_eq!(in_title("RUR", "feat: add x"), None);
        assert_eq!(in_title("RUR", "feat: RUR- later"), None);
    }

    #[test]
    fn separates_the_body_from_labels() {
        let (body, labels) =
            split_labels(&["text", "--label", "process", "--label", "ruru-core"]).unwrap();
        assert_eq!((body, labels), ("text", vec!["process", "ruru-core"]));
        assert!(split_labels(&["--label"]).is_err());
    }
}
