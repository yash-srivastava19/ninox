use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Deserialize)]
pub struct Project {
    pub name: String,
    pub path: PathBuf,
    pub github: String,
    pub base: String,
    pub gates: BTreeMap<String, Vec<String>>,
    pub ship: Ship,
    pub tracker: Tracker,
    pub private: BTreeMap<String, PathBuf>,
    pub docs: Docs,
    pub review: Review,
    pub builder: Builder,
    #[serde(default)]
    pub builder_runner: Runner,
    #[serde(default)]
    pub verifier_runner: Runner,
}

#[derive(Debug, Deserialize)]
pub struct Ship {
    pub line_limit: usize,
    pub uncounted_prefix: String,
    #[serde(default)]
    pub wording_prefixes: Vec<String>,
    pub commit_scopes: Vec<String>,
    pub branch_format: String,
    pub gates: Vec<String>,
    pub pr_body: String,
    pub footer: Option<Footer>,
}

/// Text at the end of a PR's body, only where `env` is set. A cloud session's GitHub access
/// puts a session link in the body of a new PR, which a project's lint can refuse. It keeps
/// this text in an edited one, so `ship` saves the body again right after opening the PR.
#[derive(Debug, Deserialize)]
pub struct Footer {
    pub env: String,
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct Tracker {
    pub team: String,
    pub project: String,
    pub key_prefix: String,
    pub env_file: String,
    pub env_var: String,
}

#[derive(Debug, Deserialize)]
pub struct Docs {
    pub path: PathBuf,
}

impl Project {
    pub fn base_branch(&self) -> &str {
        self.base
            .split_once('/')
            .map_or(&self.base, |(_, branch)| branch)
    }

    pub fn repos(&self) -> Vec<String> {
        let owner = self.github.split('/').next().unwrap_or_default();
        let dirs = [&self.path, &self.docs.path, &self.private["bench"]];
        dirs.iter()
            .filter_map(|dir| dir.file_name())
            .map(|name| format!("{owner}/{}", name.to_string_lossy()))
            .collect()
    }
}

pub fn ninox_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn load(name: &str) -> Result<Project, String> {
    let file = ninox_root().join("projects").join(format!("{name}.toml"));
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    let mut project: Project =
        toml::from_str(&text).map_err(|error| format!("{}: {error}", file.display()))?;
    let base = std::env::var_os("NINOX_BASE").map_or_else(ninox_root, PathBuf::from);
    project.path =
        std::env::var_os("NINOX_PATH").map_or_else(|| resolve(&base, &project.path), PathBuf::from);
    project.docs.path = resolve(&base, &project.docs.path);
    project.builder.brief = resolve(&base, &project.builder.brief);
    for path in project.private.values_mut() {
        *path = resolve(&base, path);
    }
    Ok(project)
}

fn resolve(base: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

#[derive(Debug, Deserialize)]
pub struct Builder {
    pub brief: PathBuf,
    pub max_files: usize,
    pub max_turns: usize,
}

/// Which agent CLI does a role. `claude` is started by the lead; `codex` and `grok` by dispatch.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Runner {
    #[default]
    Claude,
    Codex,
    Grok,
}

impl Runner {
    pub fn name(self) -> &'static str {
        match self {
            Runner::Claude => "claude",
            Runner::Codex => "codex",
            Runner::Grok => "grok",
        }
    }

    pub fn parse(name: &str) -> Result<Runner, String> {
        match name {
            "claude" => Ok(Runner::Claude),
            "codex" => Ok(Runner::Codex),
            "grok" => Ok(Runner::Grok),
            other => Err(format!(
                "unknown runner `{other}`: use claude, codex or grok"
            )),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Review {
    #[serde(default)]
    pub required_checks: Vec<String>,
    pub gates: Vec<ReviewGate>,
    pub watch: Vec<Watch>,
    pub unstarted: Option<Unstarted>,
}

/// When `land --without-ci` may excuse a check that the forge refused to start.
#[derive(Debug, Deserialize)]
pub struct Unstarted {
    pub message: String,
    pub safe_paths: Vec<String>,
    #[serde(default)]
    pub held_paths: Vec<String>,
    pub held_content: Option<HeldContent>,
}

/// Files matching `pattern` are held, with the files that share their name or folder.
#[derive(Debug, Deserialize)]
pub struct HeldContent {
    pub files: String,
    pub pattern: String,
}

#[derive(Debug, Deserialize)]
pub struct ReviewGate {
    pub name: String,
    pub command: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub pr_text: bool,
    #[serde(default)]
    pub paths: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Watch {
    pub name: String,
    pub prefix: String,
    pub suffix: String,
    pub section: Option<String>,
    pub flag: String,
}

#[cfg(test)]
mod tests {
    #[test]
    fn ruru_config_loads() {
        let project = super::load("ruru").unwrap();
        assert_eq!(project.ship.line_limit, 600);
        assert_eq!(project.tracker.key_prefix, "RUR");
        assert_eq!(project.gates["check"], ["./x", "check"]);
        assert_eq!(project.review.required_checks.len(), 4);
    }

    #[test]
    fn the_runner_keys_default_to_claude_and_read_each_role() {
        use super::{Project, Runner};
        let project = super::load("ruru").unwrap();
        assert_eq!(project.builder_runner, Runner::Claude);
        assert_eq!(project.verifier_runner, Runner::Claude);
        let text = std::fs::read_to_string(super::ninox_root().join("projects/ruru.toml")).unwrap();
        let text = format!("builder_runner = \"codex\"\nverifier_runner = \"grok\"\n{text}");
        let project: Project = toml::from_str(&text).unwrap();
        assert_eq!(project.builder_runner, Runner::Codex);
        assert_eq!(project.verifier_runner, Runner::Grok);
        assert!(toml::from_str::<Project>(&text.replace("grok\"", "gpt\"")).is_err());
        assert_eq!(Runner::parse("grok"), Ok(Runner::Grok));
        assert!(
            Runner::parse("x")
                .unwrap_err()
                .contains("claude, codex or grok")
        );
    }
}
