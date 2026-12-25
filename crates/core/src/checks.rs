//! The project's own checks, run before a task reaches the base branch (`integration.checks`). Each one is a command
//! run in a folder of the task's worktree: split at spaces, with no shell, so nothing is quoted or injected. The
//! program is looked up in the folder's `node_modules/.bin`, then where the package managers and the PATH have it
//! (as `deps.rs` finds its tools). No console window opens; the output goes to `logs/integrate-t<task>.log`.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

/// A check may run this long before it is stopped.
pub const TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// How many of the last lines of a failed check go in the reason.
const TAIL: usize = 15;

/// One configured check: a command and the folder (relative to the worktree) it runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub dir: String,
    pub run: String,
}

impl Check {
    /// How the check is named in a reason: `<run> in <dir>`.
    pub fn name(&self) -> String {
        if self.dir.is_empty() {
            format!("{} in the project root", self.run)
        } else {
            format!("{} in {}", self.run, self.dir)
        }
    }
}

/// The checks of the `integration.checks` setting. An entry that does not hold (no command, a folder that climbs
/// out of the worktree) is left out: the setting's validator refuses them, so this only protects against a value
/// stored by hand.
pub fn parse(setting: &Value) -> Vec<Check> {
    setting
        .as_array()
        .map(|all| {
            all.iter()
                .filter_map(|c| {
                    let run = c.get("run")?.as_str()?.trim().to_owned();
                    let dir = c
                        .get("dir")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .trim_matches(['/', '\\'])
                        .to_owned();
                    (!run.is_empty() && crate::settings::relative_dir(&dir))
                        .then_some(Check { dir, run })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The log of a task's checks, next to the install log.
pub fn log_name(task: i64) -> String {
    format!("integrate-t{task}.log")
}

/// What a program's file may end in. Windows only starts files of its own kinds, and an npm package leaves a shell
/// script without an extension next to its `.cmd`: the bare name counts there only when it already ends in one.
fn extensions(program: &str) -> &'static [&'static str] {
    const RUNS: &[&str] = &[".exe", ".cmd", ".bat"];
    let name = program.to_ascii_lowercase();
    if !cfg!(windows) || RUNS.iter().any(|e| name.ends_with(e)) {
        &[""]
    } else {
        RUNS
    }
}

fn first_file(dirs: &[PathBuf], program: &str) -> Option<PathBuf> {
    dirs.iter()
        .flat_map(|d| {
            extensions(program)
                .iter()
                .map(move |e| d.join(format!("{program}{e}")))
        })
        .find(|p| p.is_file())
}

/// Where the program of a check is: a path inside the folder, then the folder's `node_modules/.bin`, the package
/// managers' own places and the PATH.
pub fn resolve(dir: &Path, program: &str) -> Option<PathBuf> {
    if program.contains(['/', '\\']) {
        let direct = dir.join(program);
        return first_file(
            &[direct.parent()?.to_path_buf()],
            direct.file_name()?.to_str()?,
        );
    }
    let mut dirs = vec![dir.join("node_modules").join(".bin")];
    match program {
        "pnpm" => {
            dirs.extend(crate::deps::find_pnpm().and_then(|p| p.parent().map(Path::to_path_buf)))
        }
        "npm" => {
            dirs.extend(crate::deps::find_npm().and_then(|p| p.parent().map(Path::to_path_buf)))
        }
        _ => {}
    }
    dirs.extend(
        std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
            .unwrap_or_default(),
    );
    // Rust's own tools are not always on the PATH of a program started from the tray.
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    dirs.extend(home.map(|h| PathBuf::from(h).join(".cargo").join("bin")));
    first_file(&dirs, program)
}

fn stamp() -> String {
    jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%d %H:%M:%S")
        .to_string()
}

/// The last lines of what the log got from `from` on.
fn tail(log: &Path, from: u64) -> String {
    let mut bytes = Vec::new();
    if let Ok(mut f) = std::fs::File::open(log) {
        let _ = f.seek(SeekFrom::Start(from));
        let _ = f.read_to_end(&mut bytes);
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .collect();
    lines[lines.len().saturating_sub(TAIL)..].join("\n")
}

/// Run one check in the worktree `wt`, its output appended to `log`. `target` is the project's shared cargo target
/// folder. Ok when it exits with success; otherwise why not, with the last lines of its output.
pub async fn run_one(check: &Check, wt: &Path, target: &Path, log: &Path) -> Result<(), String> {
    let dir = if check.dir.is_empty() {
        wt.to_path_buf()
    } else {
        wt.join(&check.dir)
    };
    let mut words = check.run.split_whitespace();
    let Some(program) = words.next() else {
        return Err(format!("{}: there is no command to run", check.name()));
    };
    if !dir.is_dir() {
        return Err(format!(
            "{}: the folder {} does not exist in the task's worktree",
            check.name(),
            check.dir
        ));
    }
    let Some(exe) = resolve(&dir, program) else {
        return Err(format!("{}: {program} was not found", check.name()));
    };
    if let Some(parent) = log.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|e| format!("{}: cannot open the log: {e}", check.name()))?;
    let _ = writeln!(file, "== {} at {} ==", check.name(), stamp());
    let from = file.metadata().map(|m| m.len()).unwrap_or(0);
    let (out, err) = match (file.try_clone(), file.try_clone()) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            return Err(format!("{}: cannot open the log: {e}", check.name()));
        }
    };
    let _ = std::fs::create_dir_all(target);
    let step = crate::steps::step(format!("check {}", check.name()));
    let mut cmd = tokio::process::Command::new(&exe);
    cmd.args(words)
        .current_dir(&dir)
        .env("CARGO_TARGET_DIR", target)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err)
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // no console window
    let status = match tokio::time::timeout(TIMEOUT, cmd.status()).await {
        Err(_) => {
            step.say("took too long");
            let _ = writeln!(file, "== stopped after {} s ==", TIMEOUT.as_secs());
            return Err(format!(
                "{} took longer than {} minutes and was stopped",
                check.name(),
                TIMEOUT.as_secs() / 60
            ));
        }
        Ok(Err(e)) => {
            step.say(format!("cannot run: {e}"));
            return Err(format!("{}: cannot run {program}: {e}", check.name()));
        }
        Ok(Ok(s)) => s,
    };
    if status.success() {
        return Ok(());
    }
    step.say(format!("failed with {status}"));
    let last = tail(log, from);
    Err(format!(
        "{} failed{}{}",
        check.name(),
        status
            .code()
            .map_or_else(String::new, |c| format!(" (exit code {c})")),
        if last.is_empty() {
            String::new()
        } else {
            format!(":\n{last}")
        }
    ))
}

/// Run the checks one after the other; the first that fails stops the rest and is the error.
pub async fn run_all(
    checks: &[Check],
    wt: &Path,
    target: &Path,
    logs: &Path,
    task: i64,
) -> Result<(), String> {
    let log = logs.join(log_name(task));
    for check in checks {
        run_one(check, wt, target, &log).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("murmuria-checks-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_setting_is_read_and_unsafe_entries_are_left_out() {
        let all = parse(&json!([
            {"run": "cargo test --workspace"},
            {"dir": "/ui/apps/panel/", "run": " pnpm exec vitest run "},
            {"dir": "../x", "run": "evil"},
            {"dir": "C:\\x", "run": "evil"},
            {"dir": "ui", "run": ""},
            {"dir": "ui"},
            "cargo test"
        ]));
        assert_eq!(
            all,
            vec![
                Check {
                    dir: String::new(),
                    run: "cargo test --workspace".into()
                },
                Check {
                    dir: "ui/apps/panel".into(),
                    run: "pnpm exec vitest run".into()
                },
            ]
        );
        assert!(parse(&json!(null)).is_empty() && parse(&json!([])).is_empty());
        assert_eq!(all[0].name(), "cargo test --workspace in the project root");
        assert_eq!(all[1].name(), "pnpm exec vitest run in ui/apps/panel");
    }

    #[test]
    fn a_program_is_found_in_the_local_bin_before_the_path() {
        let dir = temp("resolve");
        let bin = dir.join("node_modules").join(".bin");
        std::fs::create_dir_all(&bin).unwrap();
        let name = if cfg!(windows) {
            "vitest.cmd"
        } else {
            "vitest"
        };
        std::fs::write(bin.join(name), "").unwrap();
        assert_eq!(resolve(&dir, "vitest"), Some(bin.join(name)));
        assert_eq!(resolve(&dir, name), Some(bin.join(name)));
        // npm leaves a shell script of the same name next to it, which Windows cannot start.
        std::fs::write(bin.join("vitest"), "#!/bin/sh\n").unwrap();
        assert_eq!(resolve(&dir, "vitest"), Some(bin.join(name)));
        assert!(resolve(&dir, "no-such-program-here").is_none());
        // git is always installed where these tests run.
        assert!(resolve(&dir, "git").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_passing_check_is_ok_and_a_failing_one_says_why() {
        let wt = temp("run");
        let logs = temp("run-logs");
        let target = temp("run-target");
        let pass = Check {
            dir: String::new(),
            run: "git --version".into(),
        };
        run_all(std::slice::from_ref(&pass), &wt, &target, &logs, 7)
            .await
            .unwrap();
        let log = std::fs::read_to_string(logs.join("integrate-t7.log")).unwrap();
        assert!(
            log.contains("== git --version in the project root at") && log.contains("git version")
        );

        let fail = Check {
            dir: String::new(),
            run: "git rev-parse --verify no-such-ref".into(),
        };
        let err = run_all(
            &[pass.clone(), fail.clone(), pass.clone()],
            &wt,
            &target,
            &logs,
            7,
        )
        .await
        .unwrap_err();
        assert!(
            err.starts_with(
                "git rev-parse --verify no-such-ref in the project root failed (exit code"
            ),
            "{err}"
        );
        assert!(err.lines().count() <= TAIL + 1, "{err}");
        // Only the failing check's own output is quoted, not the earlier passing one.
        assert!(!err.contains("git version"), "{err}");
        let _ = std::fs::remove_dir_all(&wt);
        let _ = std::fs::remove_dir_all(&logs);
        let _ = std::fs::remove_dir_all(&target);
    }

    #[tokio::test]
    async fn a_missing_program_or_folder_is_a_clear_error() {
        let wt = temp("missing");
        let logs = temp("missing-logs");
        let target = temp("missing-target");
        let nothing = Check {
            dir: String::new(),
            run: "no-such-program-here --x".into(),
        };
        let err = run_all(&[nothing], &wt, &target, &logs, 1)
            .await
            .unwrap_err();
        assert_eq!(
            err,
            "no-such-program-here --x in the project root: no-such-program-here was not found"
        );
        let nowhere = Check {
            dir: "ui/none".into(),
            run: "git --version".into(),
        };
        let err = run_all(&[nowhere], &wt, &target, &logs, 1)
            .await
            .unwrap_err();
        assert!(err.contains("the folder ui/none does not exist"), "{err}");
        let _ = std::fs::remove_dir_all(&wt);
        let _ = std::fs::remove_dir_all(&logs);
        let _ = std::fs::remove_dir_all(&target);
    }
}
