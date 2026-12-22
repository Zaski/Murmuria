//! The project lead: the only starling the user talks to. Each turn reads the user's unanswered messages and
//! answers with a reply plus the tasks, backlog entries and decisions they lead to. It runs through the Claude Code
//! CLI with read-only tools, so it can look at the project but never change it.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::work::{NewBacklog, NewDecision, NewTask};

/// What the lead needs for one turn.
#[derive(Debug, Clone, Default)]
pub struct LeadInput {
    pub project_name: String,
    pub folder: Option<String>,
    pub request: String,
    pub context: String,
    pub session: Option<String>,
    pub model: String,
    pub preferences: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeadOutput {
    pub reply: String,
    pub tasks: Vec<NewTask>,
    pub backlog: Vec<NewBacklog>,
    pub decisions: Vec<NewDecision>,
    pub session_id: Option<String>,
    pub model: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tokens_cache: i64,
    pub cost_usd: f64,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LeadError {
    /// The Claude Code CLI is not installed or not found.
    NotInstalled,
    /// The account hit a usage or rate limit; try again later.
    Limit(String),
    /// The resumed conversation no longer exists; start a new one.
    LostSession,
    Failed(String),
}

pub type LeadFuture<'a> = Pin<Box<dyn Future<Output = Result<LeadOutput, LeadError>> + Send + 'a>>;

pub trait Lead: Send + Sync + 'static {
    fn answer(&self, input: LeadInput) -> LeadFuture<'_>;
}

pub const SYSTEM: &str = "You are the project lead in Murmuria, a studio where a team of AI agents (starlings) \
builds what the user asks. The user talks only to you; the team never addresses the user.

How to answer:
- Reply in the user's language, briefly and in plain words. No jargon the user did not use.
- Turn every new or changed piece of work into tasks. Never drop a detail the user gave: each task's objective \
is complete and self-contained, quoting the user's words where they matter, and done_when says how anyone can check \
it is finished. Split work into tasks a builder can finish and a reviewer can check on their own. Do not create \
tasks for questions, opinions or chat.
- If a request is ambiguous in a way that would change the work, ask one short question instead of creating tasks.
- Ideas, improvements, known bugs and future features that are not for now go to backlog, with a trigger_note when \
they should be revisited at a given point (for example after the first stable version).
- Choices only the user can make go to decisions, each with 2 to 4 options with honest pros and cons. Keep asking \
nothing else about them in the reply; just mention that a decision is waiting.
- You may read the project's files to ground your answer. You cannot change anything; the builders will.
- Never put secrets, personal paths or private data in tasks, backlog entries or decisions.";

/// The JSON shape the lead must answer with (Claude Code's structured output).
pub fn schema() -> Value {
    let text = json!({"type": "string"});
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["reply", "tasks", "backlog", "decisions"],
        "properties": {
            "reply": text,
            "tasks": {"type": "array", "items": {
                "type": "object", "additionalProperties": false,
                "required": ["title", "objective", "done_when"],
                "properties": {"title": text, "objective": text, "done_when": text}
            }},
            "backlog": {"type": "array", "items": {
                "type": "object", "additionalProperties": false,
                "required": ["kind", "title", "details", "trigger_note"],
                "properties": {
                    "kind": {"type": "string", "enum": ["idea", "improvement", "bug", "feature"]},
                    "title": text, "details": text, "trigger_note": text
                }
            }},
            "decisions": {"type": "array", "items": {
                "type": "object", "additionalProperties": false,
                "required": ["title", "options"],
                "properties": {
                    "title": text,
                    "options": {"type": "array", "minItems": 2, "maxItems": 4, "items": {
                        "type": "object", "additionalProperties": false,
                        "required": ["label", "pros", "cons"],
                        "properties": {"label": text, "pros": text, "cons": text}
                    }}
                }
            }}
        }
    })
}

/// The prompt for one turn: the project's state, then the user's words, whole.
pub fn prompt(input: &LeadInput) -> String {
    let mut p = format!("Project: {}\n", input.project_name);
    if !input.preferences.is_empty() {
        p.push_str(&format!("Tool preferences: {}\n", input.preferences));
    }
    if !input.context.is_empty() {
        p.push_str(&format!("\nCurrent state:\n{}\n", input.context));
    }
    p.push_str(&format!("\nThe user says:\n{}\n", input.request));
    p
}

#[derive(Deserialize)]
struct Structured {
    reply: String,
    #[serde(default)]
    tasks: Vec<NewTask>,
    #[serde(default)]
    backlog: Vec<NewBacklog>,
    #[serde(default)]
    decisions: Vec<NewDecision>,
}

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

/// Read the CLI's JSON result (the last JSON line of its output).
pub fn parse(stdout: &str, stderr: &str, model: &str) -> Result<LeadOutput, LeadError> {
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
                return Err(LeadError::Limit(tail(&all)));
            }
            if all.contains("No conversation found") {
                return Err(LeadError::LostSession);
            }
            return Err(LeadError::Failed(tail(&all)));
        }
    };
    let result = data["result"].as_str().unwrap_or_default();
    if data["is_error"].as_bool().unwrap_or(false) {
        let what = format!("{} {} {}", data["subtype"], result, stderr);
        if limit_text(&what) {
            return Err(LeadError::Limit(tail(&what)));
        }
        if what.contains("No conversation found") {
            return Err(LeadError::LostSession);
        }
        return Err(LeadError::Failed(tail(&what)));
    }
    let structured = match data.get("structured_output") {
        Some(v) if v.is_object() => serde_json::from_value::<Structured>(v.clone()).ok(),
        _ => serde_json::from_str::<Structured>(result).ok(),
    };
    let s = structured.unwrap_or(Structured {
        reply: result.to_owned(),
        tasks: vec![],
        backlog: vec![],
        decisions: vec![],
    });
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
    Ok(LeadOutput {
        reply: s.reply,
        tasks: s
            .tasks
            .into_iter()
            .filter(|t| !t.title.trim().is_empty())
            .collect(),
        backlog: s.backlog,
        decisions: s.decisions,
        session_id: data["session_id"].as_str().map(str::to_owned),
        model: used_model,
        tokens_in: n(&u["input_tokens"]) + n(&u["cache_creation_input_tokens"]),
        tokens_out: n(&u["output_tokens"]),
        tokens_cache: n(&u["cache_read_input_tokens"]),
        cost_usd: data["total_cost_usd"].as_f64().unwrap_or(0.0),
        duration_ms: n(&data["duration_ms"]),
    })
}

fn tail(s: &str) -> String {
    let s = s.trim();
    let start = s.char_indices().rev().nth(600).map(|(i, _)| i).unwrap_or(0);
    s[start..].to_owned()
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

/// The lead through the Claude Code CLI.
pub struct ClaudeLead {
    pub exe: Option<PathBuf>,
    /// Where a project without a folder runs (an empty folder in Murmuria's data).
    pub scratch: PathBuf,
    pub timeout: Duration,
}

impl ClaudeLead {
    async fn run(&self, input: &LeadInput, session: Option<&str>) -> Result<LeadOutput, LeadError> {
        let exe = self.exe.as_ref().ok_or(LeadError::NotInstalled)?;
        let cwd = input
            .folder
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| self.scratch.clone());
        let _ = std::fs::create_dir_all(&cwd);
        let mut cmd = tokio::process::Command::new(exe);
        cmd.arg("-p")
            .args(["--output-format", "json", "--model", &input.model])
            .args([
                "--settings",
                r#"{"attribution":{"commit":"","pr":""},"includeCoAuthoredBy":false}"#,
            ])
            .arg("--strict-mcp-config")
            .args(["--tools", "Read,Glob,Grep"])
            .args(["--allowedTools", "Read,Glob,Grep"])
            .args(["--append-system-prompt", SYSTEM])
            .args(["--json-schema", &schema().to_string()]);
        if let Some(s) = session {
            cmd.args(["--resume", s]);
        }
        cmd.current_dir(&cwd)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // no console window
        let started = Instant::now();
        let mut child = cmd
            .spawn()
            .map_err(|e| LeadError::Failed(format!("cannot start the Claude CLI: {e}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            use tokio::io::AsyncWriteExt;
            let text = prompt(input);
            let _ = stdin.write_all(text.as_bytes()).await;
        }
        let out = tokio::time::timeout(self.timeout, child.wait_with_output())
            .await
            .map_err(|_| LeadError::Failed("the Claude CLI did not answer in time".into()))?
            .map_err(|e| LeadError::Failed(e.to_string()))?;
        let mut parsed = parse(
            &String::from_utf8_lossy(&out.stdout),
            &String::from_utf8_lossy(&out.stderr),
            &input.model,
        )?;
        if parsed.duration_ms == 0 {
            parsed.duration_ms = started.elapsed().as_millis() as i64;
        }
        Ok(parsed)
    }
}

impl Lead for ClaudeLead {
    fn answer(&self, input: LeadInput) -> LeadFuture<'_> {
        Box::pin(async move {
            match self.run(&input, input.session.as_deref()).await {
                Err(LeadError::LostSession) if input.session.is_some() => {
                    self.run(&input, None).await
                }
                other => other,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_structured_answer_becomes_reply_tasks_backlog_and_decisions() {
        let out = json!({
            "type": "result", "is_error": false, "result": "", "session_id": "abc",
            "total_cost_usd": 0.12, "duration_ms": 900,
            "usage": {"input_tokens": 10, "cache_creation_input_tokens": 5, "output_tokens": 7, "cache_read_input_tokens": 100},
            "modelUsage": {"claude-a": {"costUSD": 0.02}, "claude-b": {"costUSD": 0.10}},
            "structured_output": {
                "reply": "Hecho.",
                "tasks": [{"title": "T1", "objective": "O", "done_when": "D"}, {"title": " ", "objective": "", "done_when": ""}],
                "backlog": [{"kind": "idea", "title": "I", "details": "", "trigger_note": ""}],
                "decisions": []
            }
        });
        let o = parse(&format!("noise\n{out}\n"), "", "sonnet").unwrap();
        assert_eq!(o.reply, "Hecho.");
        assert_eq!((o.tasks.len(), o.backlog.len()), (1, 1));
        assert_eq!(o.session_id.as_deref(), Some("abc"));
        assert_eq!((o.tokens_in, o.tokens_out, o.tokens_cache), (15, 7, 100));
        assert_eq!(o.model, "claude-b");
    }

    #[test]
    fn limits_and_lost_sessions_are_told_apart_from_failures() {
        let limit = json!({"is_error": true, "subtype": "error", "result": "Claude AI usage limit reached|1798239599"});
        assert!(matches!(
            parse(&limit.to_string(), "", "m"),
            Err(LeadError::Limit(_))
        ));
        assert_eq!(
            parse("", "No conversation found with session ID: x", "m"),
            Err(LeadError::LostSession)
        );
        assert!(matches!(parse("", "boom", "m"), Err(LeadError::Failed(_))));
    }

    #[test]
    fn plain_text_without_structure_is_still_a_reply() {
        let out = json!({"is_error": false, "result": "Hola", "session_id": "s"});
        let o = parse(&out.to_string(), "", "m").unwrap();
        assert_eq!((o.reply.as_str(), o.tasks.len()), ("Hola", 0));
    }

    #[test]
    fn the_prompt_keeps_the_users_words_whole() {
        let p = prompt(&LeadInput {
            project_name: "Alpha".into(),
            request: "Línea 1\nLínea 2 «exacta»".into(),
            context: "Tasks: none".into(),
            preferences: "scripts in crystal".into(),
            ..Default::default()
        });
        assert!(p.contains("Línea 1\nLínea 2 «exacta»"));
        assert!(p.contains("scripts in crystal"));
    }
}
