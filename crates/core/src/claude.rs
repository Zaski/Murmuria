//! Running the Claude Code CLI: one non-interactive call with a sealed message on stdin (see `crate::envelope`) and
//! a JSON result, shared by the lead, the builders and the reviewers. Every call can be tracked by process id so a
//! panic stops it at once.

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
    /// The call ran past its time, or gave no output for too long, and was stopped.
    Stalled(String),
    Failed(String),
}

/// One tool call an agent made, from the CLI's streamed output.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub name: String,
    pub input: Value,
}

/// The CLI's JSON result.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reply {
    /// The structured output when a JSON schema was given, else Null.
    pub structured: Value,
    pub result: String,
    pub session_id: Option<String>,
    pub model: String,
    /// The effort the call was made with (`--effort`); empty when the CLI's own default was used.
    pub effort: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tokens_cache: i64,
    pub cost_usd: f64,
    pub duration_ms: i64,
    /// The tool calls made, in order; empty unless the call was traced.
    pub tools: Vec<ToolCall>,
}

/// Running calls by owner (a task id, or a negative project id for a lead), for the panic button.
pub type Procs = Arc<Mutex<HashMap<i64, u32>>>;

/// Settings every call gets: no attribution lines in commits or pull requests.
pub const SETTINGS: &str = r#"{"attribution":{"commit":"","pr":""},"includeCoAuthoredBy":false}"#;

fn limit_text(text: &str) -> bool {
    let t = text.to_lowercase();
    let reported = [
        "usage limit",
        "limit reached",
        "rate limit",
        "overloaded",
        "too many requests",
    ]
    .iter()
    .any(|k| t.contains(k));
    // "You've hit your 5-hour limit · resets 1:10am (Europe/Madrid)", and the weekly one.
    reported || (t.contains("limit") && (t.contains("hit your") || t.contains("resets")))
}

/// When a limit the CLI reported lifts, in ms. It reads `…|<unix seconds>` and `resets 1:10am (Europe/Madrid)` or
/// `resets Dec 25, 3am (Europe/Madrid)`; a time without a date is the next one to come. None when the text does not
/// say.
pub fn resets_at(text: &str, now: i64) -> Option<i64> {
    if let Some((_, tail)) = text.rsplit_once('|') {
        let digits: String = tail
            .trim()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if digits.len() >= 9
            && let Ok(secs) = digits.parse::<i64>()
        {
            return Some(secs * 1000);
        }
    }
    let lower = text.to_ascii_lowercase();
    let rest = &text[lower.find("resets")? + "resets".len()..];
    let (when, zone) = match (rest.find('('), rest.find(')')) {
        (Some(a), Some(b)) if a < b => (&rest[..a], Some(rest[a + 1..b].trim())),
        _ => (rest, None),
    };
    let tz = zone
        .and_then(|z| jiff::tz::TimeZone::get(z).ok())
        .unwrap_or_else(jiff::tz::TimeZone::system);
    let mut month = None;
    let mut day = None;
    let mut clock = None;
    for word in when.split(|c: char| c.is_whitespace() || c == ',') {
        let w = word.trim().to_ascii_lowercase();
        if w.is_empty() || w == "at" || w == "on" {
            continue;
        }
        const MONTHS: [&str; 12] = [
            "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
        ];
        if let Some(m) = MONTHS.iter().position(|m| w.starts_with(m)) {
            month = Some(m as i8 + 1);
        } else if month.is_some() && day.is_none() && w.chars().all(|c| c.is_ascii_digit()) {
            day = w.parse::<i8>().ok();
        } else if clock.is_none() {
            clock = clock_of(&w);
        }
    }
    let (hour, minute) = clock?;
    let here = jiff::Timestamp::from_millisecond(now)
        .ok()?
        .to_zoned_datetime(tz.clone());
    let at = |date: jiff::civil::Date| {
        date.at(hour, minute, 0, 0)
            .to_zoned_datetime(tz.clone())
            .ok()
    };
    let zoned = match (month, day) {
        (Some(m), Some(d)) => {
            let this_year = at(jiff::civil::Date::new(here.year(), m, d).ok()?)?;
            if this_year.timestamp() > here.timestamp() {
                this_year
            } else {
                at(jiff::civil::Date::new(here.year() + 1, m, d).ok()?)?
            }
        }
        _ => {
            let today = at(here.date())?;
            if today.timestamp() > here.timestamp() {
                today
            } else {
                at(here.date().tomorrow().ok()?)?
            }
        }
    };
    Some(zoned.timestamp().as_millisecond())
}

/// `1:10am`, `3pm`, `13:10` as hour and minute.
fn clock_of(word: &str) -> Option<(i8, i8)> {
    let (digits, pm) = if let Some(d) = word.strip_suffix("am") {
        (d, Some(false))
    } else if let Some(d) = word.strip_suffix("pm") {
        (d, Some(true))
    } else {
        (word, None)
    };
    let (h, m) = digits.split_once(':').unwrap_or((digits, "0"));
    let mut hour: i8 = h.parse().ok()?;
    let minute: i8 = m.parse().ok()?;
    if pm.is_none() && !digits.contains(':') {
        return None;
    }
    match pm {
        Some(true) if hour < 12 => hour += 12,
        Some(false) if hour == 12 => hour = 0,
        _ => {}
    }
    ((0..24).contains(&hour) && (0..60).contains(&minute)).then_some((hour, minute))
}

pub fn tail(s: &str) -> String {
    let s = s.trim();
    let start = s.char_indices().rev().nth(600).map(|(i, _)| i).unwrap_or(0);
    s[start..].to_owned()
}

/// Whether the CLI could not resume the session it was given: it is gone, or it cannot be continued. A new session
/// is the way on, not a failure to report.
/// The session cannot go on: it is gone, broken, or flagged by a safeguard that asks for a new session (every later
/// message in it would be flagged too). The caller starts a fresh one.
fn lost_session(text: &str) -> bool {
    text.contains("No conversation found")
        || text.contains("in the resumed session")
        || text.contains("[reasoning_extraction]")
        || text.contains("Start a new session")
}

/// Read the CLI's JSON result (the last JSON line of its output).
pub fn reply(stdout: &str, stderr: &str, model: &str) -> Result<Reply, CallError> {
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
            if lost_session(&all) {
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
        if lost_session(&what) {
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
    Ok(Reply {
        structured,
        result,
        session_id: data["session_id"].as_str().map(str::to_owned),
        model: used_model,
        effort: String::new(),
        tokens_in: n(&u["input_tokens"]) + n(&u["cache_creation_input_tokens"]),
        tokens_out: n(&u["output_tokens"]),
        tokens_cache: n(&u["cache_read_input_tokens"]),
        cost_usd: data["total_cost_usd"].as_f64().unwrap_or(0.0),
        duration_ms: n(&data["duration_ms"]),
        tools: Vec::new(),
    })
}

/// The tool calls in the CLI's `stream-json` output: the `tool_use` blocks of its assistant messages, in order.
pub fn tool_calls(stdout: &str) -> Vec<ToolCall> {
    stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .filter(|v| v["type"] == "assistant")
        .flat_map(|v| {
            v["message"]["content"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter(|b| b["type"] == "tool_use")
        .map(|b| ToolCall {
            name: b["name"].as_str().unwrap_or_default().to_owned(),
            input: b["input"].clone(),
        })
        .collect()
}

/// Why reading a call's output stopped before its end.
#[derive(Debug, PartialEq)]
enum ReadError {
    /// No line came for this long.
    Idle(Duration),
    Io(String),
}

/// Read a stream to its end, line by line; with `idle`, give up when no line comes for that long.
async fn read_lines<R: tokio::io::AsyncRead + Unpin>(
    reader: R,
    idle: Option<Duration>,
) -> Result<String, ReadError> {
    use tokio::io::AsyncBufReadExt;
    let mut reader = tokio::io::BufReader::new(reader);
    let mut all = Vec::new();
    loop {
        let next = match idle {
            Some(d) => tokio::time::timeout(d, reader.read_until(b'\n', &mut all))
                .await
                .map_err(|_| ReadError::Idle(d))?,
            None => reader.read_until(b'\n', &mut all).await,
        };
        match next {
            Ok(0) => return Ok(String::from_utf8_lossy(&all).into_owned()),
            Ok(_) => {}
            Err(e) => return Err(ReadError::Io(e.to_string())),
        }
    }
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
    /// How hard the model thinks: low, medium, high, xhigh or max; empty leaves it to the CLI.
    pub effort: &'a str,
    /// Arguments after `-p --output-format json|stream-json --model <model> --settings <SETTINGS> --strict-mcp-config`.
    /// The message's system prompt is added after them.
    pub args: Vec<String>,
    /// The message: only a sealed one, so no prompt is ever put together by hand.
    pub message: crate::envelope::Sealed,
    pub timeout: Duration,
    /// Stream the output (`stream-json`) to see the tool calls and catch a call that goes quiet.
    pub trace: bool,
    /// With `trace`, stop the call when no output line comes for this long.
    pub idle_timeout: Option<Duration>,
    /// Track the process under this key while it runs.
    pub track: Option<(&'a Procs, i64)>,
    /// Who is called and for what, for the core's log ("builder for task 7").
    pub what: String,
    /// Environment variables for the process, on top of the core's own.
    pub env: Vec<(String, String)>,
}

/// Run a call and read its result.
pub async fn run(call: Call<'_>) -> Result<Reply, CallError> {
    let mut cmd = tokio::process::Command::new(call.exe);
    let format = if call.trace { "stream-json" } else { "json" };
    cmd.arg("-p")
        .args(["--output-format", format, "--model", call.model])
        .args(["--settings", SETTINGS])
        .arg("--strict-mcp-config")
        .args(&call.args)
        .args(["--append-system-prompt", call.message.system()])
        .current_dir(call.cwd)
        .envs(call.env.iter().map(|(k, v)| (k, v)))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if call.trace {
        cmd.arg("--verbose");
    }
    if !call.effort.is_empty() {
        cmd.args(["--effort", call.effort]);
    }
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // no console window
    #[cfg(unix)]
    cmd.process_group(0); // its own group, so a panic stops the tools it started too
    let started = Instant::now();
    let step = crate::steps::step(if call.effort.is_empty() {
        format!("{} ({})", call.what, call.model)
    } else {
        format!("{} ({}, {} effort)", call.what, call.model, call.effort)
    });
    let mut child = cmd.spawn().map_err(|e| {
        step.say(format!("cannot start: {e}"));
        CallError::Failed(format!("cannot start the Claude CLI: {e}"))
    })?;
    let pid = child.id();
    step.say(format!("started, pid {}", pid.unwrap_or(0)));
    if let (Some((procs, key)), Some(pid)) = (call.track, pid)
        && let Ok(mut p) = procs.lock()
    {
        p.insert(key, pid);
    }
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let _ = stdin.write_all(call.message.text().as_bytes()).await;
    }
    step.say(format!(
        "prompt sent ({} bytes), waiting",
        call.message.text().len()
    ));
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let idle = if call.trace { call.idle_timeout } else { None };
    // Stdout and stderr are read at once, so a full stderr pipe never holds the call up.
    let read = async {
        let err = tokio::spawn(async move {
            match stderr {
                Some(e) => read_lines(e, None).await.unwrap_or_default(),
                None => String::new(),
            }
        });
        let out = match stdout {
            Some(o) => read_lines(o, idle).await?,
            None => String::new(),
        };
        let status = child
            .wait()
            .await
            .map_err(|e| ReadError::Io(e.to_string()))?;
        Ok::<_, ReadError>((out, err.await.unwrap_or_default(), status))
    };
    let out = tokio::time::timeout(call.timeout, read).await;
    if let Some((procs, key)) = call.track
        && let Ok(mut p) = procs.lock()
    {
        p.remove(&key);
    }
    let stalled = |why: String| {
        step.say(format!("{why}: stopping it and what it started"));
        if let Some(pid) = pid {
            kill_tree(pid);
        }
        CallError::Stalled(why)
    };
    let (stdout, stderr) = match out {
        Ok(Ok((o, e, status))) => {
            step.say(format!("exited with {status}"));
            (o, e)
        }
        Ok(Err(ReadError::Io(e))) => {
            step.say(format!("cannot read its answer: {e}"));
            return Err(CallError::Failed(e));
        }
        Ok(Err(ReadError::Idle(d))) => {
            return Err(stalled(format!(
                "the Claude CLI gave no output for {} s",
                d.as_secs()
            )));
        }
        Err(_) => {
            return Err(stalled(format!(
                "the Claude CLI did not finish in {} s",
                call.timeout.as_secs()
            )));
        }
    };
    let mut out = reply(&stdout, &stderr, call.model)?;
    if call.trace {
        out.tools = tool_calls(&stdout);
    }
    if out.duration_ms == 0 {
        out.duration_ms = started.elapsed().as_millis() as i64;
    }
    out.effort = call.effort.to_owned();
    Ok(out)
}

/// Stop a process and everything it started.
/// Stop a process and everything below it. It waits on its own thread, never on the caller's: a handler or a
/// scheduler that asks for it keeps serving.
pub fn kill_tree(pid: u32) {
    std::thread::spawn(move || {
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
    });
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

    #[test]
    fn the_five_hour_limit_is_a_limit_and_says_when_it_lifts() {
        let text = "\"success\" You've hit your 5-hour limit · resets 1:10am (Europe/Madrid)";
        let data = json!({"is_error": true, "subtype": "success", "result": "You've hit your 5-hour limit · resets 1:10am (Europe/Madrid)"});
        assert!(matches!(
            reply(&data.to_string(), "", "m"),
            Err(CallError::Limit(_))
        ));
        let madrid = jiff::tz::TimeZone::get("Europe/Madrid").unwrap();
        let ms = |y, mo, d, h, mi| {
            jiff::civil::date(y, mo, d)
                .at(h, mi, 0, 0)
                .to_zoned_datetime(madrid.clone())
                .unwrap()
                .timestamp()
                .as_millisecond()
        };
        let now = ms(2026, 12, 23, 0, 44);
        assert_eq!(resets_at(text, now), Some(ms(2026, 12, 23, 1, 10)));
        // Past that time today, it is tomorrow's.
        assert_eq!(
            resets_at(text, ms(2026, 12, 23, 2, 0)),
            Some(ms(2026, 12, 24, 1, 10))
        );
        let weekly = "You've hit your weekly limit · resets Dec 25, 3am (Europe/Madrid)";
        assert_eq!(resets_at(weekly, now), Some(ms(2026, 12, 25, 3, 0)));
        assert_eq!(
            resets_at("Claude AI usage limit reached|1798239599", now),
            Some(1_798_239_599_000)
        );
        assert_eq!(resets_at("something failed", now), None);
    }
    use serde_json::json;

    #[test]
    fn the_reply_reads_structure_usage_and_the_costliest_model() {
        let out = json!({
            "is_error": false, "result": "", "session_id": "abc", "total_cost_usd": 0.12, "duration_ms": 900,
            "usage": {"input_tokens": 10, "cache_creation_input_tokens": 5, "output_tokens": 7, "cache_read_input_tokens": 100},
            "modelUsage": {"claude-a": {"costUSD": 0.02}, "claude-b": {"costUSD": 0.10}},
            "structured_output": {"summary": "ok"}
        });
        let e = reply(&format!("noise\n{out}\n"), "", "sonnet").unwrap();
        assert_eq!(e.structured["summary"], "ok");
        assert_eq!((e.tokens_in, e.tokens_out, e.tokens_cache), (15, 7, 100));
        assert_eq!(e.model, "claude-b");
    }

    #[test]
    fn tool_calls_are_read_from_the_stream_and_the_result_is_its_last_line() {
        let lines = [
            json!({"type": "system", "subtype": "init", "session_id": "s"}),
            json!({"type": "assistant", "message": {"content": [
                {"type": "text", "text": "Looking"},
                {"type": "tool_use", "id": "1", "name": "Read", "input": {"file_path": "a.rs"}}]}}),
            json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "1", "content": "fn main() {}"}]}}),
            json!({"type": "assistant", "message": {"content": [
                {"type": "tool_use", "id": "2", "name": "Bash", "input": {"command": "cargo test"}}]}}),
            json!({"type": "result", "is_error": false, "result": "done", "session_id": "s"}),
        ];
        let out: String = lines.iter().map(|l| format!("{l}\n")).collect();
        let calls = tool_calls(&out);
        assert_eq!(
            calls,
            vec![
                ToolCall {
                    name: "Read".into(),
                    input: json!({"file_path": "a.rs"})
                },
                ToolCall {
                    name: "Bash".into(),
                    input: json!({"command": "cargo test"})
                },
            ]
        );
        assert_eq!(reply(&out, "", "m").unwrap().result, "done");
        assert!(tool_calls(&json!({"result": "x"}).to_string()).is_empty());
    }

    #[tokio::test]
    async fn a_stream_that_goes_quiet_is_caught_and_one_that_ends_is_read_whole() {
        let (mut w, r) = tokio::io::duplex(64);
        use tokio::io::AsyncWriteExt;
        w.write_all(b"one\n").await.unwrap();
        let quiet = read_lines(r, Some(Duration::from_millis(100))).await;
        assert_eq!(quiet, Err(ReadError::Idle(Duration::from_millis(100))));
        drop(w);
        let (mut w, r) = tokio::io::duplex(64);
        let writer = tokio::spawn(async move {
            for l in [b"a\n", b"b\n"] {
                tokio::time::sleep(Duration::from_millis(20)).await;
                w.write_all(l).await.unwrap();
            }
        });
        let whole = read_lines(r, Some(Duration::from_millis(500))).await;
        writer.await.unwrap();
        assert_eq!(whole, Ok("a\nb\n".into()));
    }

    #[test]
    fn limits_and_lost_sessions_are_told_apart_from_failures() {
        let limit = json!({"is_error": true, "subtype": "error", "result": "Claude AI usage limit reached|1798239599"});
        assert!(matches!(
            reply(&limit.to_string(), "", "m"),
            Err(CallError::Limit(_))
        ));
        assert_eq!(
            reply("", "No conversation found with session ID: x", "m"),
            Err(CallError::LostSession)
        );
        assert_eq!(
            reply(
                "",
                "Error: No deferred tool marker found in the resumed session.",
                "m"
            ),
            Err(CallError::LostSession)
        );
        let flagged = json!({"is_error": true, "subtype": "success",
            "result": "API Error: flagged. Start a new session, or later messages can be flagged too. Details: `[reasoning_extraction]`"});
        assert_eq!(
            reply(&flagged.to_string(), "", "m"),
            Err(CallError::LostSession),
            "a flagged session is left behind for a new one"
        );
        assert!(matches!(reply("", "boom", "m"), Err(CallError::Failed(_))));
    }
}
