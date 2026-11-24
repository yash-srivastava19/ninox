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
    let base = ninox_root();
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

#[derive(Debug, Deserialize)]
pub struct Review {
    pub gates: Vec<ReviewGate>,
    pub watch: Vec<Watch>,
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
    }
}
