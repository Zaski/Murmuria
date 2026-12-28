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
    /// The model cannot take the call yet (a local model still downloading, Ollama down, a provider busy): no call
    /// was made, and the same call can be tried again later. The text is a short state code.
    Unavailable(String),
    /// The CLI ended without an answer: something outside stopped it (the guardian, the system, a crash).
    Cut(String),
    Failed(String),
}

impl CallError {
    /// A short text for a run's note or a log line.
    pub fn text(&self) -> String {
        match self {
            CallError::Limit(t) => format!("limit: {t}"),
            CallError::NotInstalled => "the Claude CLI is not installed".to_owned(),
            CallError::LostSession => "lost session".to_owned(),
            CallError::Unavailable(t) => format!("model not available yet: {t}"),
            CallError::Failed(t) | CallError::Stalled(t) | CallError::Cut(t) => t.clone(),
        }
    }
}

/// Above this size an agent log is set aside as `<name>.old.log` (one old copy kept) and a new one starts.
pub const LOG_LIMIT: u64 = 20 * 1024 * 1024;

/// An agent's log: every line its process prints, as it prints it, under one header per call. It never holds the
/// prompt.
#[derive(Clone)]
pub struct Log(Arc<Mutex<std::fs::File>>);

impl Log {
    /// Open `path` for appending, after setting a file over `limit` aside, and write `== <title> at <time> ==`.
    pub fn open(path: &Path, title: &str, limit: u64) -> Option<Log> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        rotate(path, limit);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()?;
        let log = Log(Arc::new(Mutex::new(file)));
        let at = jiff::Timestamp::now()
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .strftime("%Y-%m-%d %H:%M:%S");
        log.write(format!("== {title} at {at} ==\n").as_bytes());
        Some(log)
    }

    pub fn write(&self, bytes: &[u8]) {
        use std::io::Write;
        if let Ok(mut f) = self.0.lock() {
            let _ = f.write_all(bytes);
        }
    }
}

/// The title of a call's log header: `builder for task 7 (claude sonnet, high effort)`.
pub fn log_title(what: &str, provider: &str, model: &str, effort: &str) -> String {
    if effort.is_empty() {
        format!("{what} ({provider} {model})")
    } else {
        format!("{what} ({provider} {model}, {effort} effort)")
    }
}

/// Set a log over `limit` aside as `<name>.old.log`, replacing the previous old copy.
pub fn rotate(path: &Path, limit: u64) {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > limit) {
        let old = path.with_extension("old.log");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(path, &old);
    }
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
    /// Why the provider ended the answer (`stop_reason`); empty when it does not say.
    pub stop: String,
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
    /// The rate-limit signals the CLI printed during the call; empty when it printed none.
    pub rate: Vec<RateSignal>,
    /// What the call was really charged, in US dollars: nothing for the plan and for local models.
    pub paid_usd: f64,
    /// How much the call was given; [`crate::runner::run_agent`] sets it on every call it makes.
    pub context: crate::orders::prompt::Context,
}

/// One rate-limit signal of the CLI: the state of one usage window.
#[derive(Debug, Clone, PartialEq)]
pub struct RateSignal {
    /// The window the CLI names (`five_hour`, `seven_day`, `seven_day_opus`, `seven_day_sonnet`, `overage`).
    pub window: String,
    /// `allowed`, `allowed_warning` or `rejected`.
    pub status: String,
    /// When the window resets, in ms.
    pub resets_at: Option<i64>,
    /// How much of the window is used, in percent (0..100).
    pub utilization: Option<f64>,
    /// The call was using the account's extra usage, which is charged by use.
    pub overage: bool,
}

/// The rate-limit signals in the CLI's output, from the `rate_limit_info` of every top-level `rate_limit_event` line:
/// one for every window it knows (`unifiedWindows`), or the one it is about when it lists none. Lines that are not JSON
/// and fields it does not know are ignored.
pub fn rate_signals(stdout: &str) -> Vec<RateSignal> {
    let signal = |window: &str, w: &Value, overage: bool| RateSignal {
        window: window.to_owned(),
        status: w["status"].as_str().unwrap_or_default().to_owned(),
        resets_at: w["resetsAt"]
            .as_f64()
            .filter(|s| s.is_finite() && *s >= 0.0)
            .map(|s| (s * 1000.0).round() as i64),
        utilization: w["utilization"]
            .as_f64()
            .filter(|u| u.is_finite() && *u >= 0.0)
            // A share of the window, a little over 1 when more than all of it is used; anything larger is a percentage.
            .map(|u| if u <= 2.0 { u * 100.0 } else { u }),
        overage,
    };
    stdout
        .lines()
        // Most lines are messages: only the ones that may be an event are parsed.
        .filter(|l| l.contains("rate_limit_event"))
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .filter(|v| v["type"] == "rate_limit_event")
        .flat_map(|v| {
            let info = &v["rate_limit_info"];
            if !info.is_object() {
                return Vec::new();
            }
            let overage = info["isUsingOverage"] == true;
            match info["unifiedWindows"].as_object().filter(|w| !w.is_empty()) {
                Some(all) => all.iter().map(|(k, w)| signal(k, w, overage)).collect(),
                None => {
                    let about = info["rateLimitType"].as_str().unwrap_or_default();
                    vec![signal(about, info, overage)]
                }
            }
        })
        .collect()
}

/// Whether a call was charged by use: with an API key instead of the plan, or on the plan's extra usage. The whole call
/// counts then, since the CLI does not say how much of it was.
fn charged(stdout: &str, rate: &[RateSignal]) -> bool {
    rate.iter().any(|r| r.overage)
        || stdout
            .lines()
            .filter(|l| l.contains("apiKeySource"))
            .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
            .filter(|v| v["type"] == "system" && v["subtype"] == "init")
            .any(|v| {
                v["apiKeySource"]
                    .as_str()
                    .is_some_and(|k| !k.is_empty() && k != "none")
            })
}

/// A call's reply with what the rest of its output says: the plan's windows and what was really charged.
fn with_signals(reply: Reply, stdout: &str) -> Reply {
    let rate = rate_signals(stdout);
    let paid_usd = if charged(stdout, &rate) {
        reply.cost_usd
    } else {
        0.0
    };
    Reply {
        rate,
        paid_usd,
        ..reply
    }
}

/// Running calls by owner (a task id, or a negative project id for a lead), for the panic button.
pub type Procs = Arc<Mutex<Running>>;

/// The process of each running call, and what the calls that ended without an answer had used by then: a limit, a stall
/// or a failure costs what it had spent all the same.
#[derive(Debug, Default)]
pub struct Running {
    pids: HashMap<i64, u32>,
    spent: HashMap<i64, Reply>,
}

impl std::ops::Deref for Running {
    type Target = HashMap<i64, u32>;
    fn deref(&self) -> &Self::Target {
        &self.pids
    }
}

impl std::ops::DerefMut for Running {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.pids
    }
}

/// What the call under `key` had used when it ended without an answer; nothing when it is not known. It is given once.
pub fn take_spent(procs: &Procs, key: i64) -> Reply {
    procs
        .lock()
        .ok()
        .and_then(|mut p| p.spent.remove(&key))
        .unwrap_or_default()
}

/// Say how much the call under `key` was given, for the run of a call that ends without an answer ([`take_spent`]).
pub(crate) fn keep_context(procs: &Procs, key: i64, context: crate::orders::prompt::Context) {
    if let Ok(mut p) = procs.lock() {
        p.spent.entry(key).or_default().context = context;
    }
}

/// The usage in the CLI's JSON result, with the model that did most of the work and the session.
fn usage_of(data: &Value, model: &str) -> Reply {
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
    Reply {
        session_id: data["session_id"].as_str().map(str::to_owned),
        model: used_model,
        tokens_in: n(&u["input_tokens"]) + n(&u["cache_creation_input_tokens"]),
        tokens_out: n(&u["output_tokens"]),
        tokens_cache: n(&u["cache_read_input_tokens"]),
        cost_usd: data["total_cost_usd"].as_f64().unwrap_or(0.0),
        duration_ms: n(&data["duration_ms"]),
        stop: data["stop_reason"].as_str().unwrap_or_default().to_owned(),
        ..Default::default()
    }
}

/// What a call that gave no answer had used, with the rate-limit signals it printed. Its result line says it; a call
/// stopped before that line has only the usage of the messages it got, with no cost, which only the CLI knows.
fn spent(stdout: &str, model: &str) -> Reply {
    let mut messages: HashMap<String, Value> = HashMap::new();
    let mut result = None;
    for v in stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
    {
        if v["type"] == "assistant" {
            // One message comes in several lines, each with the usage so far.
            let id = v["message"]["id"].as_str().unwrap_or_default().to_owned();
            messages.insert(id, v["message"]["usage"].clone());
        } else if v.get("total_cost_usd").is_some() {
            result = Some(usage_of(&v, model));
        }
    }
    let used = result.unwrap_or_else(|| {
        messages.values().fold(Reply::default(), |sum, u| {
            let one = usage_of(&serde_json::json!({ "usage": u }), model);
            Reply {
                tokens_in: sum.tokens_in + one.tokens_in,
                tokens_out: sum.tokens_out + one.tokens_out,
                tokens_cache: sum.tokens_cache + one.tokens_cache,
                ..one
            }
        })
    });
    with_signals(used, stdout)
}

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
    // In a stream every line is JSON: when the last one is not the result, the CLI was stopped halfway.
    if data["type"].as_str().is_some_and(|t| t != "result") {
        return Err(CallError::Cut(format!(
            "the Claude CLI ended without an answer {}",
            tail(stderr)
        )));
    }
    let result = data["result"].as_str().unwrap_or_default().to_owned();
    // An answer the provider stopped is an answer: who asked decides where it goes from here.
    let declined = data["stop_reason"] == crate::detect::STOP_REFUSAL;
    if !declined && data["is_error"].as_bool().unwrap_or(false) {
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
    let answered = Reply {
        structured,
        result,
        ..usage_of(&data, model)
    };
    Ok(with_signals(answered, stdout))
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

/// Read a stream to its end, line by line; with `idle`, give up when no line comes for that long. Each line also
/// goes to `log` as it comes, after `prefix`.
async fn read_lines<R: tokio::io::AsyncRead + Unpin>(
    reader: R,
    idle: Option<Duration>,
    log: Option<(&Log, &str)>,
) -> Result<String, ReadError> {
    let mut all = Vec::new();
    read_into(reader, idle, log, &mut all).await?;
    Ok(String::from_utf8_lossy(&all).into_owned())
}

/// [`read_lines`] into `all`, which keeps what came before it stopped, whatever stopped it.
async fn read_into<R: tokio::io::AsyncRead + Unpin>(
    reader: R,
    idle: Option<Duration>,
    log: Option<(&Log, &str)>,
    all: &mut Vec<u8>,
) -> Result<(), ReadError> {
    use tokio::io::AsyncBufReadExt;
    let mut reader = tokio::io::BufReader::new(reader);
    loop {
        let start = all.len();
        let next = match idle {
            Some(d) => tokio::time::timeout(d, reader.read_until(b'\n', all))
                .await
                .map_err(|_| ReadError::Idle(d))?,
            None => reader.read_until(b'\n', all).await,
        };
        if let Some((log, prefix)) = log
            && all.len() > start
        {
            let mut line = prefix.as_bytes().to_vec();
            line.extend_from_slice(&all[start..]);
            if !line.ends_with(b"\n") {
                line.push(b'\n');
            }
            log.write(&line);
        }
        match next {
            Ok(0) => return Ok(()),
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
    /// Where the process's output goes, line by line, as it comes.
    pub log: Option<Log>,
}

/// The arguments that stop a call once it has cost `usd` (for [`Call::args`]): a call on extra usage may spend no more
/// than its grant has left. Rounded down to the cent, so the CLI never gets more than is left.
pub fn max_budget_args(usd: f64) -> Vec<String> {
    let cents = (usd.max(0.0) * 100.0 + 1e-9).floor() / 100.0;
    vec!["--max-budget-usd".into(), format!("{cents:.2}")]
}

/// The arguments and the extra environment a call's process is started with.
pub fn command_parts(call: &Call<'_>) -> (Vec<String>, Vec<(String, String)>) {
    let format = if call.trace { "stream-json" } else { "json" };
    let mut args: Vec<String> = [
        "-p",
        "--output-format",
        format,
        "--model",
        call.model,
        "--settings",
        SETTINGS,
        "--strict-mcp-config",
    ]
    .map(String::from)
    .into();
    args.extend(call.args.iter().cloned());
    args.extend([
        "--append-system-prompt".into(),
        call.message.system().to_owned(),
    ]);
    if call.trace {
        args.push("--verbose".into());
    }
    if !call.effort.is_empty() {
        args.extend(["--effort".into(), call.effort.to_owned()]);
    }
    (args, call.env.clone())
}

/// A file removed when the call that read it ends.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A batch file (an npm install's `claude.cmd`) cannot be given an argument with line breaks, so for one the system
/// prompt goes in a file the CLI reads (`--append-system-prompt-file`), removed when the call ends.
fn system_in_file(exe: &Path, args: &mut [String]) -> Result<Option<TempFile>, CallError> {
    let batch = exe
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let Some(i) = args.iter().position(|a| a == "--append-system-prompt") else {
        return Ok(None);
    };
    if !batch || i + 1 >= args.len() {
        return Ok(None);
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("murmuria-system-{}-{n}.txt", std::process::id()));
    std::fs::write(&path, &args[i + 1])
        .map_err(|e| CallError::Failed(format!("cannot write the system prompt file: {e}")))?;
    args[i] = "--append-system-prompt-file".into();
    args[i + 1] = path.to_string_lossy().into_owned();
    Ok(Some(TempFile(path)))
}

/// Run a call and read its result.
pub async fn run(call: Call<'_>) -> Result<Reply, CallError> {
    let mut cmd = tokio::process::Command::new(call.exe);
    let (mut args, env) = command_parts(&call);
    let _system_file = system_in_file(call.exe, &mut args)?;
    cmd.args(&args)
        .current_dir(call.cwd)
        .envs(env)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(murmuria_platform::WORK_FLAGS);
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
        p.spent.remove(&key);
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
    let log = call.log.clone();
    let err_log = call.log.clone();
    let mut heard = Vec::new();
    // Stdout and stderr are read at once, so a full stderr pipe never holds the call up.
    let read = async {
        let err = tokio::spawn(async move {
            match stderr {
                Some(e) => read_lines(e, None, err_log.as_ref().map(|l| (l, "[stderr] ")))
                    .await
                    .unwrap_or_default(),
                None => String::new(),
            }
        });
        if let Some(o) = stdout {
            read_into(o, idle, log.as_ref().map(|l| (l, "")), &mut heard).await?;
        }
        let status = child
            .wait()
            .await
            .map_err(|e| ReadError::Io(e.to_string()))?;
        Ok::<_, ReadError>((err.await.unwrap_or_default(), status))
    };
    let out = tokio::time::timeout(call.timeout, read).await;
    let stdout = String::from_utf8_lossy(&heard);
    if let Some((procs, key)) = call.track
        && let Ok(mut p) = procs.lock()
    {
        p.remove(&key);
    }
    // A call that gives no answer leaves what it had used for its run's record ([`take_spent`]).
    let unanswered = |e: CallError| {
        if let Some((procs, key)) = call.track
            && let Ok(mut p) = procs.lock()
        {
            p.spent.insert(key, spent(&stdout, call.model));
        }
        e
    };
    let note = |text: &str| {
        if let Some(l) = &call.log {
            l.write(format!("-- {text}\n").as_bytes());
        }
    };
    let stalled = |why: String| {
        note(&why);
        step.say(format!("{why}: stopping it and what it started"));
        unanswered(CallError::Stalled(why))
    };
    // Before anything returns: dropping the child ends it alone, and what it started could no longer be found.
    if matches!(out, Err(_) | Ok(Err(ReadError::Idle(_))))
        && let Some(pid) = pid
    {
        let stop = tokio::task::spawn_blocking(move || kill_tree_now(pid));
        let _ = tokio::time::timeout(Duration::from_secs(10), stop).await;
    }
    let stderr = match out {
        Ok(Ok((e, status))) => {
            note(&format!("exited with {status}"));
            step.say(format!("exited with {status}"));
            e
        }
        Ok(Err(ReadError::Io(e))) => {
            step.say(format!("cannot read its answer: {e}"));
            return Err(unanswered(CallError::Failed(e)));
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
    let mut out = reply(&stdout, &stderr, call.model).map_err(unanswered)?;
    if call.trace {
        out.tools = tool_calls(&stdout);
    }
    if out.duration_ms == 0 {
        out.duration_ms = started.elapsed().as_millis() as i64;
    }
    out.effort = call.effort.to_owned();
    Ok(out)
}

/// Stop a process and everything below it. It waits on its own thread, never on the caller's: a handler or a
/// scheduler that asks for it keeps serving.
pub fn kill_tree(pid: u32) {
    std::thread::spawn(move || kill_tree_now(pid));
}

/// [`kill_tree`], done when it returns. The process must still be running: what it started is found through it.
fn kill_tree_now(pid: u32) {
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

/// Stop one tracked agent and everything below it; false when none runs under that key. Its entry goes at once. An
/// entry with pid 0 is a call still waiting to start (for the local model, or on an HTTP answer): removing it is
/// what stops it, and there is no process to kill.
pub fn kill_one(procs: &Procs, key: i64) -> bool {
    let pid = procs.lock().ok().and_then(|mut p| p.remove(&key));
    if let Some(pid) = pid
        && pid != 0
    {
        kill_tree(pid);
    }
    pid.is_some()
}

/// The most starlings an order's formation has, and so the member keys [`kill_task`] stops.
pub const MEMBER_SLOTS: i64 = 4;

/// The process key of one starling's call in a work order's formation: below every task id, writer key
/// (`crate::drafts::writer_key`) and direction key (`crate::direction::direction_key`).
pub fn member_key(task: i64, slot: i64) -> i64 {
    -(1i64 << 41) - task * 8 - slot.clamp(0, 7)
}

/// Stop a task's call and the call of every starling of its formation; false when none ran.
pub fn kill_task(procs: &Procs, task: i64) -> bool {
    let mut any = kill_one(procs, task);
    for slot in 1..=MEMBER_SLOTS {
        any |= kill_one(procs, member_key(task, slot));
    }
    any
}

/// Stop every tracked call, waiting ones included; how many there were.
pub fn kill_all(procs: &Procs) -> usize {
    let pids: Vec<u32> = procs
        .lock()
        .map(|mut p| p.drain().map(|(_, pid)| pid).collect())
        .unwrap_or_default();
    for pid in pids.iter().filter(|p| **p != 0) {
        kill_tree(*pid);
    }
    pids.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_call_out_of_time_ends_with_everything_it_started() {
        let dir = crate::db::tests::temp_dir("claude-out-of-time");
        std::fs::create_dir_all(&dir).unwrap();
        // The call starts another program, which leaves a mark every second for as long as it lives.
        #[cfg(windows)]
        let (exe, files) = (
            dir.join("cli.cmd"),
            [
                ("cli.cmd", "@echo off\r\ncmd /c \"%~dp0beat.cmd\"\r\n"),
                (
                    "beat.cmd",
                    "@echo off\r\n:again\r\necho x>> \"%~dp0beats\"\r\nping -n 2 127.0.0.1 >nul\r\ngoto again\r\n",
                ),
            ],
        );
        #[cfg(unix)]
        let (exe, files) = (
            dir.join("cli.sh"),
            [
                ("cli.sh", "#!/bin/sh\nsh \"$(dirname \"$0\")/beat.sh\"\n"),
                (
                    "beat.sh",
                    "while true; do echo x >> \"$(dirname \"$0\")/beats\"; sleep 1; done\n",
                ),
            ],
        );
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let out = run(Call {
            exe: &exe,
            cwd: &dir,
            model: "opus",
            effort: "",
            args: vec![],
            message: crate::envelope::Envelope::new("You build.")
                .say("Do it")
                .seal(),
            timeout: Duration::from_secs(4),
            trace: false,
            idle_timeout: None,
            track: None,
            what: "a call that never ends".into(),
            env: vec![],
            log: None,
        })
        .await;
        assert!(matches!(out, Err(CallError::Stalled(_))), "{out:?}");
        let beats = || std::fs::read(dir.join("beats")).unwrap_or_default().len();
        let then = beats();
        assert!(then > 0, "the other program was running");
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(beats(), then, "nothing it started lives on");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A `rate_limit_event` line of `--output-format stream-json --verbose`, as the CLI prints it.
    const RATE_EVENT: &str = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed_warning","resetsAt":1798304400,"rateLimitType":"seven_day","utilization":0.81,"overageStatus":"rejected","overageDisabledReason":"org_level_disabled","isUsingOverage":false,"surpassedThreshold":0.75,"unifiedWindows":{"five_hour":{"utilization":0.25,"resetsAt":1798243800,"status":"allowed"},"seven_day":{"utilization":0.81,"resetsAt":1798304400,"status":"allowed_warning","surpassedThreshold":0.75}},"usageScopes":{"others":{}},"overageEnabled":false},"uuid":"00000000-0000-4000-8000-000000000001","session_id":"00000000-0000-4000-8000-000000000002","written_at":"2026-01-01T00:00:00.000Z"}"#;
    /// The result line of `--output-format json`: it carries no rate-limit field.
    const JSON_RESULT: &str = r#"{"duration_api_ms":769,"stop_reason":"end_turn","session_id":"00000000-0000-4000-8000-000000000002","total_cost_usd":0.00032892,"usage":{"input_tokens":2,"cache_creation_input_tokens":0,"cache_read_input_tokens":32572,"output_tokens":6},"modelUsage":{"claude-haiku-5-5":{"inputTokens":2,"outputTokens":6,"costUSD":0.00032892}},"is_error":false,"num_turns":1,"subtype":"success","result":"Ok.","type":"result","duration_ms":869,"uuid":"00000000-0000-4000-8000-000000000003"}"#;

    fn event(info: Value) -> String {
        json!({"type": "rate_limit_event", "rate_limit_info": info}).to_string()
    }

    #[test]
    fn the_rate_limit_event_of_the_cli_is_read() {
        let signals = rate_signals(&format!("{RATE_EVENT}\n{JSON_RESULT}\n"));
        assert_eq!(
            signals,
            [
                RateSignal {
                    window: "five_hour".into(),
                    status: "allowed".into(),
                    resets_at: Some(1_798_243_800_000),
                    utilization: Some(25.0),
                    overage: false,
                },
                RateSignal {
                    window: "seven_day".into(),
                    status: "allowed_warning".into(),
                    resets_at: Some(1_798_304_400_000),
                    utilization: Some(81.0),
                    overage: false,
                }
            ],
            "every window it knows, not only the one the event is about"
        );
        assert!(rate_signals(JSON_RESULT).is_empty());
        assert!(rate_signals("").is_empty());
    }

    #[test]
    fn a_rate_signal_without_the_optional_fields_still_counts() {
        let signals = rate_signals(&event(
            json!({"status": "rejected", "rateLimitType": "five_hour"}),
        ));
        assert_eq!(
            signals,
            vec![RateSignal {
                window: "five_hour".into(),
                status: "rejected".into(),
                resets_at: None,
                utilization: None,
                overage: false,
            }]
        );
    }

    #[test]
    fn utilization_is_read_as_a_fraction_or_as_percent() {
        let of = |u: Value| {
            rate_signals(&event(json!({"status": "allowed", "utilization": u})))[0].utilization
        };
        assert_eq!(of(json!(0.5)), Some(50.0));
        assert_eq!(of(json!(1)), Some(100.0));
        assert_eq!(of(json!(1.5)), Some(150.0));
        assert_eq!(of(json!(0)), Some(0.0));
        assert_eq!(of(json!(81.5)), Some(81.5));
        assert_eq!(of(json!(-1)), None);
        assert_eq!(of(json!("0.5")), None);
    }

    #[test]
    fn a_reset_in_seconds_is_given_in_ms() {
        let at = |v: Value| {
            rate_signals(&event(json!({"status": "allowed", "resetsAt": v})))[0].resets_at
        };
        assert_eq!(at(json!(1_798_243_800)), Some(1_798_243_800_000));
        assert_eq!(at(json!(1_798_243_800.5)), Some(1_798_243_800_500));
        assert_eq!(at(json!("soon")), None);
    }

    #[test]
    fn a_broken_line_is_skipped() {
        let out = format!(
            "{{\"type\":\"rate_limit_event\",\"rate_limit_info\":{{\"sta\n{RATE_EVENT}\nnot json\n[1]\n"
        );
        assert_eq!(rate_signals(&out).len(), 2);
        let no_info = json!({"type": "rate_limit_event", "rate_limit_info": "x"}).to_string();
        assert!(rate_signals(&no_info).is_empty());
    }

    #[test]
    fn the_words_rate_limit_event_in_a_message_are_no_signal() {
        let tool_result = json!({"type": "user", "message": {"content": [{"type": "tool_result",
            "content": RATE_EVENT}]}})
        .to_string();
        let assistant = json!({"type": "assistant", "message": {"id": "a", "content": [
            {"type": "text", "text": RATE_EVENT}]}})
        .to_string();
        let nested = json!({"type": "assistant", "message": {"type": "rate_limit_event",
            "rate_limit_info": {"status": "rejected"}}})
        .to_string();
        assert!(rate_signals(&format!("{tool_result}\n{assistant}\n{nested}\n")).is_empty());
    }

    #[test]
    fn only_a_key_or_the_extra_usage_charges_a_call() {
        let init = |key: &str| {
            json!({"type": "system", "subtype": "init", "apiKeySource": key}).to_string()
        };
        let paid = |first: &str| {
            let r = reply(&format!("{first}\n{JSON_RESULT}\n"), "", "haiku").unwrap();
            assert_eq!(r.cost_usd, 0.00032892, "the estimate stays the same");
            r.paid_usd
        };
        assert_eq!(paid(&init("none")), 0.0, "the plan");
        assert_eq!(paid(RATE_EVENT), 0.0, "the plan");
        assert_eq!(paid(&init("ANTHROPIC_API_KEY")), 0.00032892);
        let extra = event(json!({"status": "allowed", "isUsingOverage": true}));
        assert_eq!(paid(&extra), 0.00032892);
    }

    #[test]
    fn a_reply_and_a_call_without_an_answer_carry_the_signals() {
        let out = format!("{RATE_EVENT}\n{JSON_RESULT}\n");
        let ok = reply(&out, "", "haiku").unwrap();
        assert_eq!(ok.rate, rate_signals(RATE_EVENT));
        assert_eq!(ok.rate.len(), 2);
        assert!(reply(JSON_RESULT, "", "haiku").unwrap().rate.is_empty());

        let limited = json!({"type": "result", "is_error": true, "subtype": "success",
            "result": "You've hit your 5-hour limit · resets 1:10am (Europe/Madrid)", "total_cost_usd": 0.1,
            "usage": {"input_tokens": 1, "output_tokens": 1}})
        .to_string();
        let rejected = event(
            json!({"status": "rejected", "rateLimitType": "five_hour", "resetsAt": 1_798_243_800}),
        );
        let out = format!("{rejected}\n{limited}\n");
        let text = reply(&out, "", "haiku").unwrap_err().text();
        assert!(text.starts_with("limit: "), "{text}");
        let used = spent(&out, "haiku");
        assert_eq!(used.rate.len(), 1);
        assert_eq!(used.rate[0].status, "rejected");
        assert_eq!(used.rate[0].window, "five_hour");
        // A call cut before its result line keeps them too.
        assert_eq!(
            spent(&format!("{rejected}\n{{\"cut"), "haiku").rate.len(),
            1
        );
    }

    #[test]
    fn a_call_without_an_answer_still_says_what_it_had_used() {
        let said = |id: &str, out: i64| {
            json!({"type": "assistant", "message": {"id": id, "content": [],
                "usage": {"input_tokens": 1, "cache_creation_input_tokens": 10, "cache_read_input_tokens": 100, "output_tokens": out}}})
            .to_string()
        };
        let cut = json!({"type": "result", "is_error": true, "result": "You've hit your 5-hour limit", "total_cost_usd": 9.03,
            "usage": {"input_tokens": 139, "cache_creation_input_tokens": 400, "cache_read_input_tokens": 17000, "output_tokens": 97}});
        // Stopped by a limit: the CLI closes with its own account.
        let r = spent(&format!("{}\n{cut}\n", said("a", 5)), "opus");
        assert_eq!(
            (r.tokens_in, r.tokens_out, r.tokens_cache, r.cost_usd),
            (539, 97, 17000, 9.03)
        );
        // Killed before that: what its messages used, each message counted once.
        let r = spent(
            &[said("a", 2), said("a", 5), said("b", 7), "{\"cut".into()].join("\n"),
            "opus",
        );
        assert_eq!(
            (r.tokens_in, r.tokens_out, r.tokens_cache, r.cost_usd),
            (22, 12, 200, 0.0)
        );
        assert_eq!(spent("", "opus"), Reply::default());
        assert!(
            matches!(reply(&said("a", 2), "", "opus"), Err(CallError::Cut(_))),
            "a stream cut halfway is no answer"
        );

        let procs = Procs::default();
        procs.lock().unwrap().spent.insert(7, r.clone());
        assert_eq!(take_spent(&procs, 7), r);
        assert_eq!(take_spent(&procs, 7), Reply::default(), "given once");
    }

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
        let quiet = read_lines(r, Some(Duration::from_millis(100)), None).await;
        assert_eq!(quiet, Err(ReadError::Idle(Duration::from_millis(100))));
        drop(w);
        let (mut w, r) = tokio::io::duplex(64);
        let writer = tokio::spawn(async move {
            for l in [b"a\n", b"b\n"] {
                tokio::time::sleep(Duration::from_millis(20)).await;
                w.write_all(l).await.unwrap();
            }
        });
        let whole = read_lines(r, Some(Duration::from_millis(500)), None).await;
        writer.await.unwrap();
        assert_eq!(whole, Ok("a\nb\n".into()));
    }

    #[tokio::test]
    async fn the_log_gets_a_header_and_every_line_as_it_comes() {
        let dir = crate::db::tests::temp_dir("agent-log");
        let path = dir.join("t7.log");
        let title = log_title("builder for task 7", "claude", "sonnet", "high");
        let log = Log::open(&path, &title, LOG_LIMIT).unwrap();
        let (mut w, r) = tokio::io::duplex(64);
        use tokio::io::AsyncWriteExt;
        w.write_all(b"first\nsecond").await.unwrap();
        drop(w);
        let read = read_lines(r, None, Some((&log, "[stderr] ")))
            .await
            .unwrap();
        assert_eq!(read, "first\nsecond");
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].starts_with("== builder for task 7 (claude sonnet, high effort) at ")
                && lines[0].ends_with(" =="),
            "{}",
            lines[0]
        );
        assert_eq!(&lines[1..], ["[stderr] first", "[stderr] second"]);
        assert_eq!(
            log_title("coach for task 7", "ollama", "qwen3.8:27b", ""),
            "coach for task 7 (ollama qwen3.8:27b)"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_full_log_is_set_aside_with_one_old_copy() {
        let dir = crate::db::tests::temp_dir("agent-log-rotate");
        let path = dir.join("lead-p1.log");
        std::fs::write(&path, "x".repeat(64)).unwrap();
        std::fs::write(dir.join("lead-p1.old.log"), "older").unwrap();
        let log = Log::open(&path, "lead of project 1 (claude sonnet)", 32).unwrap();
        log.write(b"new\n");
        assert_eq!(
            std::fs::read_to_string(dir.join("lead-p1.old.log")).unwrap(),
            "x".repeat(64),
            "the full log became the old copy, the older one is gone"
        );
        let fresh = std::fs::read_to_string(&path).unwrap();
        assert!(fresh.starts_with("== lead of project 1") && fresh.ends_with("new\n"));
        // Under the limit, nothing moves.
        drop(log);
        Log::open(&path, "again", 1024).unwrap();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("== again at ")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_command_has_the_model_the_effort_and_the_extra_environment() {
        let call = Call {
            exe: Path::new("claude"),
            cwd: Path::new("."),
            model: "qwen3.8:27b",
            effort: "",
            args: vec!["--tools".into(), "Read".into()],
            message: crate::envelope::Envelope::new("You build.")
                .data("task", "secret prompt")
                .seal(),
            timeout: Duration::from_secs(1),
            trace: true,
            idle_timeout: None,
            track: None,
            what: "x".into(),
            env: vec![("ANTHROPIC_AUTH_TOKEN".into(), "ollama".into())],
            log: None,
        };
        let (args, env) = command_parts(&call);
        assert_eq!(
            &args[..5],
            [
                "-p",
                "--output-format",
                "stream-json",
                "--model",
                "qwen3.8:27b"
            ]
        );
        assert!(args.contains(&"--verbose".to_owned()) && !args.contains(&"--effort".to_owned()));
        assert!(
            !args.iter().any(|a| a.contains("secret prompt")),
            "the prompt goes on stdin"
        );
        assert_eq!(
            env,
            vec![("ANTHROPIC_AUTH_TOKEN".to_owned(), "ollama".to_owned())]
        );
        let (args, _) = command_parts(&Call {
            effort: "high",
            trace: false,
            ..call
        });
        assert!(args.ends_with(&["--effort".to_owned(), "high".to_owned()]));
        assert!(args.contains(&"json".to_owned()));
    }

    #[test]
    fn a_call_on_extra_usage_is_stopped_at_what_is_left_rounded_down() {
        assert_eq!(max_budget_args(4.567), ["--max-budget-usd", "4.56"]);
        assert_eq!(max_budget_args(0.3), ["--max-budget-usd", "0.30"]);
        assert_eq!(max_budget_args(-1.0), ["--max-budget-usd", "0.00"]);
        let (args, _) = command_parts(&Call {
            exe: Path::new("claude"),
            cwd: Path::new("."),
            model: "opus",
            effort: "",
            args: max_budget_args(2.0),
            message: crate::envelope::Envelope::new("You build.").seal(),
            timeout: Duration::from_secs(1),
            trace: false,
            idle_timeout: None,
            track: None,
            what: "x".into(),
            env: Vec::new(),
            log: None,
        });
        // The flag only works with --print, which every call has.
        assert_eq!(args[0], "-p");
        let at = args.iter().position(|a| a == "--max-budget-usd").unwrap();
        assert_eq!(args[at + 1], "2.00");
    }

    #[test]
    fn stopping_a_call_that_waits_removes_it_and_kills_nothing() {
        let procs = Procs::default();
        procs.lock().unwrap().insert(7, 0);
        assert!(kill_one(&procs, 7));
        assert!(procs.lock().unwrap().is_empty());
        assert!(!kill_one(&procs, 7), "nothing runs under that key any more");
        procs.lock().unwrap().extend([(-1, 0), (8, 0)]);
        assert_eq!(kill_all(&procs), 2);
        assert!(procs.lock().unwrap().is_empty());
    }

    #[test]
    fn member_keys_are_their_own_and_stopping_a_task_stops_its_members() {
        let mut seen = std::collections::HashSet::new();
        for task in [1, 2, 9, 1_000, 1 << 30] {
            for slot in 1..=MEMBER_SLOTS {
                let key = member_key(task, slot);
                assert!(seen.insert(key), "one key per task and slot");
                assert!(key < 0, "never a task id");
                assert_ne!(key, crate::drafts::writer_key(task));
                assert!(key < crate::direction::direction_key(task, 63));
            }
        }
        let procs = Procs::default();
        procs.lock().unwrap().extend([
            (7, 0),
            (member_key(7, 1), 0),
            (member_key(7, 4), 0),
            (8, 0),
            (member_key(8, 1), 0),
        ]);
        assert!(kill_task(&procs, 7));
        let mut left: Vec<i64> = procs.lock().unwrap().keys().copied().collect();
        left.sort_unstable();
        assert_eq!(left, [member_key(8, 1), 8]);
        assert!(!kill_task(&procs, 7), "nothing of task 7 runs any more");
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
