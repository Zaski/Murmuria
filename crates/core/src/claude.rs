//! Running the Claude Code CLI: one non-interactive call with a prompt on stdin and a JSON result, shared by the
//! lead, the builders and the reviewers. Every call can be tracked by process id so a panic stops it at once.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Why a call did not give an answer.
#[derive(Debug, Clone, PartialEq)]
pub enum CallError {
    /// The Claude Code CLI is not installed or not found.
    NotInstalled,
    /// The account hit a usage or rate limit; try again later.
    Limit(String),
    /// The resumed conversation no longer exists; start a new one.
    LostSession,
    Failed(String),
}

/// The CLI's JSON result.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Envelope {
    /// The structured output when a JSON schema was given, else Null.
    pub structured: Value,
    pub result: String,
    pub session_id: Option<String>,
    pub model: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tokens_cache: i64,
    pub cost_usd: f64,
    pub duration_ms: i64,
}

/// Running calls by owner (a task id, or a negative project id for a lead), for the panic button.
pub type Procs = Arc<Mutex<HashMap<i64, u32>>>;

/// Settings every call gets: no attribution lines in commits or pull requests.
pub const SETTINGS: &str = r#"{"attribution":{"commit":"","pr":""},"includeCoAuthoredBy":false}"#;

fn limit_text(text: &str) -> bool {
    let t = text.to_lowercase();
    [
        "usage limit",
        "limit reached",
        "rate limit",
        "overloaded",
        "too many requests",
    ]
    .iter()
    .any(|k| t.contains(k))
}

pub fn tail(s: &str) -> String {
    let s = s.trim();
    let start = s.char_indices().rev().nth(600).map(|(i, _)| i).unwrap_or(0);
    s[start..].to_owned()
}

/// Read the CLI's JSON result (the last JSON line of its output).
pub fn envelope(stdout: &str, stderr: &str, model: &str) -> Result<Envelope, CallError> {
    let line = stdout
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('{'))
        .unwrap_or("");
    let data: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(_) => {
            let all = format!("{stdout}\n{stderr}");
            if limit_text(&all) {
                return Err(CallError::Limit(tail(&all)));
            }
            if all.contains("No conversation found") {
                return Err(CallError::LostSession);
            }
            return Err(CallError::Failed(tail(&all)));
        }
    };
    let result = data["result"].as_str().unwrap_or_default().to_owned();
    if data["is_error"].as_bool().unwrap_or(false) {
        let what = format!("{} {} {}", data["subtype"], result, stderr);
        if limit_text(&what) {
            return Err(CallError::Limit(tail(&what)));
        }
        if what.contains("No conversation found") {
            return Err(CallError::LostSession);
        }
        return Err(CallError::Failed(tail(&what)));
    }
    let structured = match data.get("structured_output") {
        Some(v) if v.is_object() => v.clone(),
        _ => serde_json::from_str::<Value>(&result)
            .ok()
            .filter(Value::is_object)
            .unwrap_or(Value::Null),
    };
    let u = &data["usage"];
    let n = |v: &Value| v.as_i64().unwrap_or(0);
    let used_model = data["modelUsage"]
        .as_object()
        .and_then(|m| {
            m.iter()
                .max_by(|a, b| {
                    let c = |v: &Value| v["costUSD"].as_f64().unwrap_or(0.0);
                    c(a.1).total_cmp(&c(b.1))
                })
                .map(|(k, _)| k.clone())
        })
        .unwrap_or_else(|| model.to_owned());
    Ok(Envelope {
        structured,
        result,
        session_id: data["session_id"].as_str().map(str::to_owned),
        model: used_model,
        tokens_in: n(&u["input_tokens"]) + n(&u["cache_creation_input_tokens"]),
        tokens_out: n(&u["output_tokens"]),
        tokens_cache: n(&u["cache_read_input_tokens"]),
        cost_usd: data["total_cost_usd"].as_f64().unwrap_or(0.0),
        duration_ms: n(&data["duration_ms"]),
    })
}

/// Where the Claude Code CLI is: MURMURIA_CLAUDE, the PATH, or its usual install folders.
pub fn find_claude() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MURMURIA_CLAUDE").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let names: &[&str] = if cfg!(windows) {
        &["claude.exe", "claude.cmd"]
    } else {
        &["claude"]
    };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        dirs.push(Path::new(&home).join(".local").join("bin"));
        dirs.push(Path::new(&home).join(".claude").join("local"));
    }
    if let Some(app) = std::env::var_os("APPDATA") {
        dirs.push(Path::new(&app).join("npm"));
    }
    dirs.iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

/// One call.
pub struct Call<'a> {
    pub exe: &'a Path,
    pub cwd: &'a Path,
    pub model: &'a str,
    /// Arguments after `-p --output-format json --model <model> --settings <SETTINGS> --strict-mcp-config`.
    pub args: Vec<String>,
    pub prompt: String,
    pub timeout: Duration,
    /// Track the process under this key while it runs.
    pub track: Option<(&'a Procs, i64)>,
}

/// Run a call and read its result.
pub async fn run(call: Call<'_>) -> Result<Envelope, CallError> {
    let mut cmd = tokio::process::Command::new(call.exe);
    cmd.arg("-p")
        .args(["--output-format", "json", "--model", call.model])
        .args(["--settings", SETTINGS])
        .arg("--strict-mcp-config")
        .args(&call.args)
        .current_dir(call.cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // no console window
    #[cfg(unix)]
    cmd.process_group(0); // its own group, so a panic stops the tools it started too
    let started = Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|e| CallError::Failed(format!("cannot start the Claude CLI: {e}")))?;
    let pid = child.id();
    if let (Some((procs, key)), Some(pid)) = (call.track, pid)
        && let Ok(mut p) = procs.lock()
    {
        p.insert(key, pid);
    }
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let _ = stdin.write_all(call.prompt.as_bytes()).await;
    }
    let out = tokio::time::timeout(call.timeout, child.wait_with_output()).await;
    if let Some((procs, key)) = call.track
        && let Ok(mut p) = procs.lock()
    {
        p.remove(&key);
    }
    let out = match out {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return Err(CallError::Failed(e.to_string())),
        Err(_) => {
            if let Some(pid) = pid {
                kill_tree(pid);
            }
            return Err(CallError::Failed(
                "the Claude CLI did not finish in time".into(),
            ));
        }
    };
    let mut env = envelope(
        &String::from_utf8_lossy(&out.stdout),
        &String::from_utf8_lossy(&out.stderr),
        call.model,
    )?;
    if env.duration_ms == 0 {
        env.duration_ms = started.elapsed().as_millis() as i64;
    }
    Ok(env)
}

/// Stop a process and everything it started.
pub fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .creation_flags(0x0800_0000)
            .output();
    }
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill")
            .args(["-KILL", &format!("-{pid}")])
            .output();
    }
}

/// Stop every tracked call.
/// Stop one tracked agent and everything below it; false when none runs under that key.
pub fn kill_one(procs: &Procs, key: i64) -> bool {
    let pid = procs.lock().ok().and_then(|p| p.get(&key).copied());
    if let Some(pid) = pid {
        kill_tree(pid);
    }
    pid.is_some()
}

pub fn kill_all(procs: &Procs) -> usize {
    let pids: Vec<u32> = procs
        .lock()
        .map(|p| p.values().copied().collect())
        .unwrap_or_default();
    for pid in &pids {
        kill_tree(*pid);
    }
    pids.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_envelope_reads_structure_usage_and_the_costliest_model() {
        let out = json!({
            "is_error": false, "result": "", "session_id": "abc", "total_cost_usd": 0.12, "duration_ms": 900,
            "usage": {"input_tokens": 10, "cache_creation_input_tokens": 5, "output_tokens": 7, "cache_read_input_tokens": 100},
            "modelUsage": {"claude-a": {"costUSD": 0.02}, "claude-b": {"costUSD": 0.10}},
            "structured_output": {"summary": "ok"}
        });
        let e = envelope(&format!("noise\n{out}\n"), "", "sonnet").unwrap();
        assert_eq!(e.structured["summary"], "ok");
        assert_eq!((e.tokens_in, e.tokens_out, e.tokens_cache), (15, 7, 100));
        assert_eq!(e.model, "claude-b");
    }

    #[test]
    fn limits_and_lost_sessions_are_told_apart_from_failures() {
        let limit = json!({"is_error": true, "subtype": "error", "result": "Claude AI usage limit reached|1798239599"});
        assert!(matches!(
            envelope(&limit.to_string(), "", "m"),
            Err(CallError::Limit(_))
        ));
        assert_eq!(
            envelope("", "No conversation found with session ID: x", "m"),
            Err(CallError::LostSession)
        );
        assert!(matches!(
            envelope("", "boom", "m"),
            Err(CallError::Failed(_))
        ));
    }
}
