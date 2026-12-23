//! The project lead: the only starling the user talks to. Each turn reads the user's unanswered messages and
//! answers with a reply plus the tasks, backlog entries and decisions they lead to. It runs through the Claude Code
//! CLI with read-only tools, so it can look at the project but never change it.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::work::{NewBacklog, NewDecision, NewTask};

/// What the lead needs for one turn.
#[derive(Debug, Clone, Default)]
pub struct LeadInput {
    pub project_id: i64,
    pub project_name: String,
    pub folder: Option<String>,
    pub request: String,
    pub context: String,
    pub session: Option<String>,
    pub model: String,
    /// low, medium, high, xhigh or max; empty leaves it to the CLI.
    pub effort: String,
    pub preferences: String,
    /// "auto" or "manual" (the project.mode setting).
    pub mode: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeadOutput {
    pub reply: String,
    pub tasks: Vec<NewTask>,
    pub backlog: Vec<NewBacklog>,
    pub decisions: Vec<NewDecision>,
    pub session_id: Option<String>,
    pub model: String,
    pub effort: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tokens_cache: i64,
    pub cost_usd: f64,
    pub duration_ms: i64,
}

pub use crate::claude::CallError as LeadError;
pub use crate::claude::find_claude;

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
it is finished. Split work into tasks a builder can finish and a reviewer can check on their own. size: small for a \
clear change of a few lines with little risk (it skips the review by another agent; automatic checks still run), large \
for work that needs care, normal otherwise. Do not create \
tasks for questions, opinions or chat.
- If a request is ambiguous in a way that would change the work, ask one short question instead of creating tasks.
- Ideas, improvements, known bugs and future features that are not for now go to backlog, with a trigger_note when \
they should be revisited at a given point (for example after the first stable version).
- Choices only the user can make go to decisions (see the rules for asking below) and, when one belongs with \
others, a group (the same group title for related decisions). kind says what sort of choice it is: product, \
design, technical, process or cost. iterates is 0 for a new decision. The reply never carries the question, its \
options or its explanation: one short line saying a decision is waiting in the Decisions panel is enough.
- Every task names its department: direction, product, architecture, frontend, backend, data, security, quality, \
operations or art. When a task can only start after others, list them: after_tasks with the ids of existing tasks, \
after_new with the positions (1 is the first) of tasks earlier in your own list.
- The working mode is in the prompt. Autopilot: decide yourself the choices you or a department head can settle \
(reversible, small, or clearly following the user's direction), say in the reply what you decided and why in one \
line, and ask only what is truly the user's: product direction, money or usage, anything hard to undo. Manual: every \
choice is the user's, and the tasks you create wait for their go-ahead before anyone starts them.
- The Product department has a head. Before the architect, they review every task that is not small and every \
product task against the user's request and the project's feature list, sharpen a vague objective or done_when, \
and in autopilot settle the product choices a department head can settle. Do not duplicate that work: put in \
decisions only what is truly the user's.
- When the user sends feedback on a decision without choosing, answer with its next round: a decision with \
iterates set to that decision's id, the same title unless it changed, and options revised from every note.
- You may read the project's files to ground your answer. You cannot change anything; the builders will.
- Never put secrets, personal paths or private data in tasks, backlog entries or decisions.";

/// A decision of the lead: a question shaped like any other, plus its group and the round it revises.
fn decision_schema() -> Value {
    let mut d = crate::work::ask_schema();
    d["properties"]["group"] = json!({"type": "string"});
    d["properties"]["iterates"] = json!({"type": "integer"});
    d["properties"]["options"]["minItems"] = json!(2);
    if let Some(r) = d["required"].as_array_mut() {
        r.extend([json!("group"), json!("iterates")]);
    }
    d
}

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
                "required": ["title", "objective", "done_when", "size", "department", "after_tasks", "after_new"],
                "properties": {"title": text, "objective": text, "done_when": text,
                    "size": {"type": "string", "enum": ["small", "normal", "large"]},
                    "department": {"type": "string", "enum": crate::work::DEPARTMENTS},
                    "after_tasks": {"type": "array", "items": {"type": "integer"}},
                    "after_new": {"type": "array", "items": {"type": "integer"}}}
            }},
            "backlog": {"type": "array", "items": {
                "type": "object", "additionalProperties": false,
                "required": ["kind", "title", "details", "trigger_note"],
                "properties": {
                    "kind": {"type": "string", "enum": ["idea", "improvement", "bug", "feature"]},
                    "title": text, "details": text, "trigger_note": text
                }
            }},
            "decisions": {"type": "array", "items": decision_schema()}
        }
    })
}

/// The prompt for one turn: the project's state, then the user's words, whole.
pub fn prompt(input: &LeadInput) -> String {
    let mut p = format!("Project: {}\n", input.project_name);
    if !input.preferences.is_empty() {
        p.push_str(&format!("Tool preferences: {}\n", input.preferences));
    }
    p.push_str(if input.mode == "manual" {
        "Working mode: manual\n"
    } else {
        "Working mode: autopilot\n"
    });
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

/// Read the CLI's JSON result as the lead's answer.
pub fn parse(stdout: &str, stderr: &str, model: &str) -> Result<LeadOutput, LeadError> {
    crate::claude::envelope(stdout, stderr, model).map(env_to_output)
}

/// The lead through the Claude Code CLI.
pub struct ClaudeLead {
    pub exe: Option<PathBuf>,
    /// Where a project without a folder runs (an empty folder in Murmuria's data).
    pub scratch: PathBuf,
    pub timeout: Duration,
    pub procs: crate::claude::Procs,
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
        let mut args: Vec<String> = [
            "--tools",
            "Read,Glob,Grep",
            "--allowedTools",
            "Read,Glob,Grep",
            "--append-system-prompt",
        ]
        .map(String::from)
        .into();
        args.push(format!("{SYSTEM}\n{}", crate::work::HOW_TO_ASK));
        args.extend(["--json-schema".into(), schema().to_string()]);
        if let Some(s) = session {
            args.extend(["--resume".into(), s.to_owned()]);
        }
        let env = crate::claude::run(crate::claude::Call {
            exe,
            cwd: &cwd,
            model: &input.model,
            effort: &input.effort,
            args,
            prompt: prompt(input),
            timeout: self.timeout,
            trace: false,
            idle_timeout: None,
            track: Some((&self.procs, -input.project_id)),
            what: format!("lead of project {}", input.project_id),
            env: vec![],
        })
        .await?;
        let out = env_to_output(env);
        Ok(out)
    }
}

fn env_to_output(e: crate::claude::Envelope) -> LeadOutput {
    let s = serde_json::from_value::<Structured>(e.structured.clone()).unwrap_or(Structured {
        reply: e.result.clone(),
        tasks: vec![],
        backlog: vec![],
        decisions: vec![],
    });
    LeadOutput {
        reply: s.reply,
        tasks: s
            .tasks
            .into_iter()
            .filter(|t| !t.title.trim().is_empty())
            .collect(),
        backlog: s.backlog,
        decisions: s.decisions,
        session_id: e.session_id,
        model: e.model,
        effort: e.effort,
        tokens_in: e.tokens_in,
        tokens_out: e.tokens_out,
        tokens_cache: e.tokens_cache,
        cost_usd: e.cost_usd,
        duration_ms: e.duration_ms,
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
