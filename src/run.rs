use std::path::Path;
use std::process::Command;

const SALIENT_CAP: usize = 20;

pub struct Outcome {
    pub ok: bool,
    pub output: String,
}

pub fn capture(program: &str, args: &[&str], dir: &Path) -> Result<Outcome, String> {
    capture_with_env(program, args, dir, &[])
}

pub fn capture_with_env(
    program: &str,
    args: &[&str],
    dir: &Path,
    env: &[(&str, &str)],
) -> Result<Outcome, String> {
    if !dir.is_dir() {
        return Err(format!(
            "cannot run `{program}`: the directory {} does not exist (a relative `path` in projects/<name>.toml is read from the ninox checkout that built this binary; set NINOX_PATH to point at the project)",
            dir.display()
        ));
    }
    let output = Command::new(program)
        .args(args)
        .current_dir(dir)
        .envs(env.iter().copied())
        .output()
        .map_err(|error| format!("could not start `{program}`: {error}"))?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Ok(Outcome {
        ok: output.status.success(),
        output: text,
    })
}

/// Success prints one line; failure prints only the lines that say what broke.
pub fn salient(output: &str) -> String {
    const MARKERS: &[&str] = &[
        "error",
        "warning",
        "FAILED",
        "panicked",
        "-->",
        "Diff in",
        "mismatch",
        "did not compile",
        "Sanitizer",
        "sanitizer",
    ];
    let lines: Vec<&str> = output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let marked: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| MARKERS.iter().any(|marker| line.contains(marker)))
        .collect();
    let chosen = if marked.is_empty() {
        &lines[lines.len().saturating_sub(SALIENT_CAP)..]
    } else {
        &marked[..]
    };
    chosen
        .iter()
        .take(SALIENT_CAP)
        .copied()
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::{capture, salient};
    use std::path::Path;

    #[test]
    fn sanitizer_and_compile_failures_are_kept() {
        let text = "sanitizers FAIL (3 programs)\n  a: did not compile: x\n  b: AddressSanitizer: failed to map\nnoise";
        assert_eq!(
            salient(text),
            "sanitizers FAIL (3 programs)\n  a: did not compile: x\n  b: AddressSanitizer: failed to map"
        );
    }

    #[test]
    fn keeps_only_marked_lines_when_present() {
        let text = "noise\nerror: boom\nmore noise\n --> src/a.rs:1\n";
        assert_eq!(salient(text), "error: boom\n --> src/a.rs:1");
    }

    #[test]
    fn falls_back_to_the_tail() {
        let text: String = (0..40).map(|n| format!("line {n}\n")).collect();
        let shown = salient(&text);
        assert_eq!(shown.lines().count(), 20);
        assert!(shown.ends_with("line 39"));
    }

    #[test]
    fn a_missing_directory_is_named_instead_of_blaming_the_program() {
        let error = capture("git", &["status"], Path::new("/no/such/dir"))
            .err()
            .unwrap();
        assert!(
            error.contains("/no/such/dir") && error.contains("does not exist"),
            "{error}"
        );
        assert!(!error.contains("could not start"), "{error}");
    }
}
