//! The project's work in the database: the conversation with the lead, tasks, the backlog, decisions, settings and
//! the cost of every agent call.

use std::future::Future;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::db::{Project, Sqlite, now_ms};
use crate::protocol::{self, Kind, Msg, Who};
use crate::usage::{ChosenRow, UsageCell, UsagePoint, UsageRow, UsageTotals};

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct ProjectSummary {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub project: Project,
    pub todo: i64,
    /// Tasks waiting for the owner's go-ahead (manual mode).
    pub proposed: i64,
    /// Tasks held by a limit or a cap until they may go on.
    pub paused: i64,
    pub working: i64,
    /// Tasks blocked until the owner makes a decision (the decision is counted among the pending ones).
    pub waiting: i64,
    /// Tasks blocked for any other reason.
    pub blocked: i64,
    pub done: i64,
    pub pending_decisions: i64,
    pub open_backlog: i64,
    pub last_activity: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Message {
    pub id: i64,
    pub project_id: i64,
    pub author: String,
    pub kind: String,
    pub body: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow)]
pub struct Task {
    pub id: i64,
    pub project_id: i64,
    pub parent_id: Option<i64>,
    pub title: String,
    pub objective: String,
    pub done_when: String,
    pub request: String,
    pub state: String,
    pub stage: String,
    pub review_round: i64,
    pub waiting_for: String,
    pub outcome: String,
    pub size: String,
    pub branch: String,
    /// For a piece, the summary of the work orders its head wrote; empty before that.
    pub plan: String,
    /// The key of the department that owns the task (the house's or the project's own); empty when not said.
    pub department: String,
    /// Who created it: the lead, Project direction, a head (a work order), a starling.
    pub created_by: String,
    pub paused_until: Option<i64>,
    pub pause_reason: String,
    /// The decision the task waits for while blocked by an agent's question.
    pub blocked_by_decision: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub state_changed_at: i64,
    /// The request it was filed for, when Project direction filed it.
    pub request_id: Option<i64>,
    /// Where the task stands in Integration: empty (not started, or switched off), pending (committed, waiting to
    /// be moved onto the base branch), integrated, failed (stopped; running it again repeats the integration) or
    /// kept (its unfinished work sits on a `kept/` branch).
    pub integration: String,
    /// The commit its worktree started from.
    pub base_sha: String,
    /// Its commit on the base branch once integrated.
    pub main_sha: String,
    pub integrated_at: Option<i64>,
    /// The paths its branch changes, as a JSON list (`touches()` reads it).
    pub touches: String,
    /// The phase this piece is worked in; empty follows its project's.
    pub phase: String,
    /// Its title and what the owner gets from it, in the owner's words; empty when nobody wrote them.
    pub owner_title: String,
    pub owner_summary: String,
    /// What the owner has now that it is finished, in the owner's words.
    pub owner_result: String,
    /// How the owner sees it or tries it, and the page of the panel it is on, when it is on one.
    pub owner_try: String,
    pub owner_screen: String,
    pub objective_id: Option<i64>,
    /// How much it is worth to the owner: high, medium, low or empty.
    pub value: String,
    /// Its place in the queue: the lower, the sooner.
    pub rank: Option<i64>,
    /// When the owner saw it done.
    pub seen_at: Option<i64>,
}

impl Task {
    /// The paths the task's branch changes; empty when none are known yet.
    pub fn touches(&self) -> Vec<String> {
        serde_json::from_str(&self.touches).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct NewTask {
    pub title: String,
    #[serde(default)]
    pub objective: String,
    #[serde(default)]
    pub done_when: String,
    /// small (no review by another agent), normal or large.
    #[serde(default = "normal")]
    pub size: String,
    /// The key of the department that owns it; kept only when the project has that department, else empty.
    #[serde(default)]
    pub department: String,
    /// Existing tasks (ids) that must be done first.
    #[serde(default)]
    pub after_tasks: Vec<i64>,
    /// Tasks earlier in the same list (1 is the first) that must be done first.
    #[serde(default)]
    pub after_new: Vec<i64>,
    /// What the owner gets from it, in the owner's language.
    #[serde(default)]
    pub owner_summary: String,
    /// high, medium, low or empty.
    #[serde(default)]
    pub value: String,
}

/// The kinds of decision, for filtering.
pub const DECISION_KINDS: &[&str] = &["product", "design", "technical", "process", "cost"];

/// A point of the parity review against the first Murmuria: the owner answers and comments on each, and the
/// answers are gathered into one recovery plan, so choosing one does not call the lead. Not offered to agents.
pub const PARITY: &str = "parity";

fn normal() -> String {
    "normal".into()
}

/// waiting_user is no longer used: an agent's question is a decision, and its task is blocked by it.
pub const TASK_STATES: &[&str] = &[
    "todo",
    "working",
    "waiting_user",
    "blocked",
    "paused",
    "done",
    "cancelled",
];

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct BacklogEntry {
    pub id: i64,
    pub project_id: i64,
    pub kind: String,
    pub title: String,
    pub details: String,
    pub state: String,
    pub trigger_note: String,
    pub author: String,
    /// Who goes through it: the owner, or the team (a head).
    pub audience: String,
    pub department: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// The decision on this entry waiting for the owner, if any (its newest round).
    pub open_decision_id: Option<i64>,
    /// The latest decision made on this entry: the record of why it changed.
    pub last_decision_id: Option<i64>,
}

/// An entry with the decisions on it (a literal, for `concat!`).
macro_rules! backlog_select {
    () => {
        "SELECT b.*,
           (SELECT max(d.id) FROM decisions d WHERE d.backlog_id = b.id AND d.state <> 'decided'
              AND NOT EXISTS (SELECT 1 FROM decisions n WHERE n.previous_id = d.id)) AS open_decision_id,
           (SELECT max(d.id) FROM decisions d WHERE d.backlog_id = b.id AND d.state = 'decided') AS last_decision_id
         FROM backlog b"
    };
}

/// What a backlog decision's option does to its entry.
pub const BACKLOG_EFFECTS: &[&str] = &["", "planned", "dropped"];
/// What a kickoff decision's option does to its plan: go ahead, or do not go on.
pub const KICKOFF_EFFECTS: &[&str] = &["go", "dropped"];
/// What an option of the decision about a cancelled task's kept work does: keep the branch, or delete it. The
/// order is the draft's: the option at the same position in the draft has the same effect.
pub const KEPT_EFFECTS: &[&str] = &["keep_work", "drop_work"];
/// Who asks the decision about kept work.
pub const KEPT_ASKER: &str = "integrator";
/// What an option of the decision about a song the coach proposes does: add it to the project, add it to every
/// project, or leave it out. The order is the draft's, as for kept work.
pub const SONG_EFFECTS: &[&str] = &["add_song_project", "add_song_global", "drop_song"];
/// Who asks the decision about a proposed song.
pub const SONG_ASKER: &str = "coach";
/// What an option of the decision about a temporary specialty Silbo settles does: keep it for the department, or let
/// it go. The order is the draft's, as for kept work.
pub const SPECIALTY_EFFECTS: &[&str] = &["keep_specialty", "drop_specialty"];
/// Who asks the decision about a temporary specialty (the improvement department, where Silbo works).
pub const SPECIALTY_ASKER: &str = "improvement";
/// What an option of the two questions about paid extra usage does: say no (on either), say yes to the first, or
/// confirm on the second (see `outage::extra`).
pub const EXTRA_EFFECTS: &[&str] = &["extra_no", "extra_yes", "extra_confirm"];
/// The answers to extra usage that only the owner may give: no one deciding for them can spend their money.
pub const OWNER_ONLY_EFFECTS: &[&str] = &["extra_yes", "extra_confirm"];
/// Who asks the questions about extra usage.
pub const EXTRA_ASKER: &str = "engineering";

/// The effects only the core sets on a decision that `asked_by` asks, in the draft's order, if it asks one.
pub fn asker_effects(asked_by: &str) -> Option<&'static [&'static str]> {
    match asked_by {
        KEPT_ASKER => Some(KEPT_EFFECTS),
        SONG_ASKER => Some(SONG_EFFECTS),
        SPECIALTY_ASKER => Some(SPECIALTY_EFFECTS),
        EXTRA_ASKER => Some(EXTRA_EFFECTS),
        _ => None,
    }
}
/// What an option of a head's ruling on a work order at its round cap does: commit the order's change as it is, or
/// drop the order. The order is the draft's, as for kept work.
pub const RULING_EFFECTS: &[&str] = &["accept_order", "drop_order"];
/// What an option of the decision about a part a restricted model refused does: move it to an unrestricted model, or
/// drop the order. The order is the draft's, as for kept work.
pub const REFUSAL_EFFECTS: &[&str] = &["reroute", "drop_order"];
/// The purposes a decision may have (see `Decision::purpose`).
pub const DECISION_PURPOSES: &[&str] = &["", "kickoff", "behalf"];

/// Free text made safe for one part of a chat notice: the panel splits a notice's body at `|`, so each one becomes
/// `/`, and every run of white space is one space.
pub fn notice_part(text: &str) -> String {
    text.replace('|', "/")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` within `max` characters, ended where a reader would end it: after its last whole sentence when that keeps
/// half of it at least, else after its last whole word, with an ellipsis. One endless word is cut as it comes.
pub fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    let Some((end, _)) = text.char_indices().nth(max) else {
        return text.to_owned();
    };
    let half = end / 2;
    let sentence = text[..end]
        .char_indices()
        .rfind(|(i, c)| {
            matches!(c, '.' | '!' | '?') && text[i + 1..].starts_with(char::is_whitespace)
        })
        .map(|(i, _)| i + 1);
    if let Some(i) = sentence.filter(|i| *i >= half) {
        return text[..i].to_owned();
    }
    // The ellipsis takes one of the characters.
    let room = text
        .char_indices()
        .nth(max.saturating_sub(1))
        .map_or(end, |(i, _)| i);
    match text[..room]
        .rfind(char::is_whitespace)
        .filter(|i| *i >= half)
    {
        Some(i) => format!(
            "{}…",
            text[..i].trim_end_matches(|c: char| !c.is_alphanumeric())
        ),
        None => text[..end].to_owned(),
    }
}

/// Why a decision on a backlog entry could not be opened.
#[derive(Debug)]
pub enum BacklogDecisionError {
    NotFound,
    /// Only proposed entries are decided this way.
    NotProposed,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for BacklogDecisionError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(e)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct NewBacklog {
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub details: String,
    #[serde(default)]
    pub trigger_note: String,
    /// The department whose work it comes from, for its head to go through; empty when none is known.
    #[serde(default, skip_deserializing)]
    pub department: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct BacklogPatch {
    pub kind: Option<String>,
    pub title: Option<String>,
    pub details: Option<String>,
    pub state: Option<String>,
    pub trigger_note: Option<String>,
}

/// A comment on a backlog entry. Comments never change the entry's state.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct BacklogComment {
    pub id: i64,
    pub backlog_id: i64,
    pub body: String,
    pub author: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct NewComment {
    #[serde(default)]
    pub body: String,
}

pub const BACKLOG_KINDS: &[&str] = &["idea", "improvement", "bug", "feature"];
pub const BACKLOG_STATES: &[&str] = &["proposed", "open", "planned", "done", "dropped"];

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct DecisionOption {
    pub id: i64,
    pub decision_id: i64,
    pub label: String,
    pub pros: String,
    pub cons: String,
    pub body: String,
    /// A picture: a path inside the project's folder.
    pub media: String,
    /// The owner's note on this option.
    pub note: String,
    pub starred: bool,
    /// The option in one line, for the at-a-glance view; body has the detail.
    pub summary: String,
    /// The one the asker recommends.
    pub recommended: bool,
    /// What choosing it does to the decision's backlog entry (see BACKLOG_EFFECTS).
    pub effect: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Decision {
    pub id: i64,
    pub project_id: i64,
    pub title: String,
    pub weight: String,
    pub state: String,
    pub decided_by: Option<String>,
    pub chosen: Option<i64>,
    pub group_id: Option<i64>,
    pub group_title: Option<String>,
    pub context: String,
    /// Decisions are iterated in rounds; previous_id is the round this one revises.
    pub round: i64,
    pub previous_id: Option<i64>,
    /// The owner's general comment on this round.
    pub comment: String,
    pub feedback_sent_at: Option<i64>,
    /// A later round revises this one: it is history.
    pub superseded: bool,
    /// Who asks: the lead, a department head, a builder.
    pub asked_by: String,
    /// What kind of choice it is (see DECISION_KINDS).
    pub kind: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// What is at stake, in one plain sentence; context has the long explanation.
    pub summary: String,
    /// Why the recommended option, in one sentence.
    pub recommendation: String,
    /// The backlog entry this decision accepts or drops.
    pub backlog_id: Option<i64>,
    /// The request it belongs to, when Project direction asked it.
    pub request_id: Option<i64>,
    /// Empty for an ordinary decision; kickoff (the go-ahead on a request's plan) or behalf (a choice Project
    /// direction made or proposes for the owner).
    pub purpose: String,
    /// For a behalf decision, how it was reached: alone, heads or specialist.
    pub basis: String,
    /// Why it is asked, and what the product gains (filled when the lead rewrote a starling's question).
    pub why: String,
    pub improves: String,
    /// Who wrote what the owner reads: empty (the asker), "trina" (the lead rewrote the starling's draft) or
    /// "draft" (the lead could not, so it is the starling's draft as it was).
    pub written_by: String,
    /// The starling's original question as JSON, kept for reference; empty when there was no draft.
    pub draft: String,
    #[sqlx(skip)]
    pub options: Vec<DecisionOption>,
    /// The tasks blocked until this decision is made.
    #[sqlx(skip)]
    pub blocks: Vec<BlockedTask>,
}

/// A task a decision blocks.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockedTask {
    pub task_id: i64,
    pub title: String,
}

/// The tasks blocked by decisions, of one project or of one decision: (decision id, task).
async fn blocked_tasks(
    pool: &sqlx::SqlitePool,
    project: Option<i64>,
    decision: Option<i64>,
) -> Result<Vec<(i64, BlockedTask)>, sqlx::Error> {
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT blocked_by_decision, id, title FROM tasks
         WHERE state = 'blocked' AND blocked_by_decision IS NOT NULL
           AND coalesce(?1, project_id) = project_id AND coalesce(?2, blocked_by_decision) = blocked_by_decision
         ORDER BY id",
    )
    .bind(project)
    .bind(decision)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(d, task_id, title)| (d, BlockedTask { task_id, title }))
        .collect())
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NewOption {
    pub label: String,
    #[serde(default)]
    pub pros: String,
    #[serde(default)]
    pub cons: String,
    #[serde(default, alias = "details")]
    pub body: String,
    #[serde(default)]
    pub media: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub recommended: bool,
    /// What choosing it does to the decision's backlog entry; only a backlog decision sets it.
    #[serde(skip)]
    pub effect: String,
    /// In the lead's version of a draft: the number (from 1) of the draft's option this one is, so what the draft's
    /// option does (its effect) follows the option whatever its label or place. 0 when not said.
    #[serde(default, skip_serializing)]
    pub of: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NewDecision {
    pub title: String,
    pub options: Vec<NewOption>,
    /// The group's title; empty for none (a new round keeps its previous round's group).
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub context: String,
    /// The id of the decision this round revises; 0 or absent for a new decision.
    #[serde(default)]
    pub iterates: Option<i64>,
    /// What kind of choice it is (see DECISION_KINDS); product when not said.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub recommendation: String,
    /// Who asks (a role, or "claude"); the lead when not said.
    #[serde(default)]
    pub asked_by: String,
    /// Already decided by whoever asks, as the position of the chosen option (0 is the first): the owner sees it
    /// in the history and can still choose another.
    #[serde(default)]
    pub decided: Option<usize>,
    /// The backlog entry the decision is about; only a backlog decision sets it, and a new round inherits it.
    #[serde(skip)]
    pub backlog_id: Option<i64>,
    /// The request it belongs to; only Project direction sets it, from inside the core.
    #[serde(skip)]
    pub request_id: Option<i64>,
    /// kickoff or behalf (see `Decision::purpose`); only Project direction sets it.
    #[serde(skip)]
    pub purpose: String,
    /// How a behalf decision was reached; only Project direction sets it.
    #[serde(skip)]
    pub basis: String,
    /// The work order a head's ruling at the round cap is about; only the core sets it.
    #[serde(skip)]
    pub ruling_task: Option<i64>,
    /// The task that waits for the answer; only the core sets it.
    #[serde(skip)]
    pub for_task: Option<i64>,
}

/// The JSON shape of a question for the owner, shared by the lead and every starling that may ask.
pub fn ask_schema() -> serde_json::Value {
    let text = serde_json::json!({"type": "string"});
    serde_json::json!({
        "type": "object", "additionalProperties": false,
        "required": ["title", "summary", "context", "kind", "recommendation", "options"],
        "properties": {
            "title": text, "summary": text, "context": text, "recommendation": text,
            "kind": {"type": "string", "enum": DECISION_KINDS},
            "options": {"type": "array", "maxItems": 4, "items": {
                "type": "object", "additionalProperties": false,
                "required": ["label", "summary", "details", "pros", "cons", "recommended"],
                "properties": {"label": text, "summary": text, "details": text, "pros": text, "cons": text,
                    "recommended": {"type": "boolean"}}
            }}
        }
    })
}

/// How to put a question to the owner: the same rules for the lead and the starlings.
pub const HOW_TO_ASK: &str = "How to ask the user (a decision): write it the way a client director of a studio would put a choice to the client who hired it. title: the question in under ten words. summary: one plain sentence on what is at stake for the user, no jargon, no file names. context: the longer explanation, shown only when the user asks for it. options: 2 to 4 (none only when the user must provide something rather than choose), each with a label of a few words, a one-line summary, details, honest pros and cons as short phrases separated by «; », and recommended true on the one you recommend. recommendation: why that one, in one sentence.";

/// What one agent call cost.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Run {
    pub project_id: i64,
    pub task_id: Option<i64>,
    pub role: String,
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tokens_cache: i64,
    /// What it would cost paid by use: an estimate for the plan, 0 for a local model.
    pub cost_usd: f64,
    /// What was really charged ([`crate::money`]).
    pub paid_usd: f64,
    pub duration_ms: i64,
    pub ok: bool,
    pub note: String,
    pub started_at: i64,
    /// What the run came to (`detect::Outcome`), empty when it was not judged; the reason goes in `note`.
    pub outcome: String,
    /// A short hash of the run's answer, to tell a repeat of the previous round.
    pub digest: String,
    /// The request the run worked for (Project direction's calls).
    pub request_id: Option<i64>,
    /// The model a starling was moved up from after a failed round; empty when it was not.
    pub escalated_from: String,
    /// The seat of a work order's formation the run worked in; None for the order's own calls.
    pub member: Option<i64>,
    /// The restricted model that refused the seat's work and that the run was moved off; empty when it was not.
    pub rerouted_from: String,
    /// The grant of paid extra usage the run spent (`outage::extra`); None for a run within the plan.
    pub extra_grant_id: Option<i64>,
    /// The size of the whole sealed message the call received, in characters.
    pub brief_chars: i64,
    /// The part of it the head chose to pass (`orders::prompt::measure`); 0 for a call with none.
    pub passed_chars: i64,
}

/// The unrestricted model that took Trina's turn because she refused to pass the request on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeadFallback {
    /// The model's ref, which coordinates the request from then on.
    pub model: String,
    /// The model's name as the chat's notice says it.
    pub label: String,
    /// Why her turn was moved (what she declined).
    pub reason: String,
}

/// Everything one turn of Trina's produced, written in one transaction.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeadTurn {
    pub project_id: i64,
    pub reply: String,
    /// The owner's words the turn answered (the request's original).
    pub owner_words: String,
    /// The request the turn wrote, checked by the code; it is linked to the reply.
    pub request: Option<crate::requests::Fitted>,
    /// Glossary entries learned in the turn, checked by the code.
    pub terms: Vec<crate::requests::NewTerm>,
    /// The glossary entries the owner's words used, recorded on the request.
    pub used_terms: Vec<i64>,
    pub backlog: Vec<NewBacklog>,
    pub decisions: Vec<NewDecision>,
    pub session_id: Option<String>,
    /// Set when an unrestricted model took the turn in Trina's place: the request it wrote is stored with it.
    pub fallback: Option<LeadFallback>,
}

/// A decision with its group's title and whether a later round revises it (a literal, for `concat!`).
macro_rules! decision_select {
    () => {
        "SELECT d.*, g.title AS group_title,
           EXISTS (SELECT 1 FROM decisions n WHERE n.previous_id = d.id) AS superseded
         FROM decisions d LEFT JOIN decision_groups g ON g.id = d.group_id"
    };
}

/// Store a decision (or a new round of one) with its options, inside a transaction.
pub(crate) async fn insert_decision(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    project: i64,
    d: &NewDecision,
    now: i64,
) -> Result<i64, sqlx::Error> {
    // A new round: only of a decision of the same project; it keeps that decision's group and backlog entry.
    let previous: Option<(i64, i64, Option<i64>, Option<i64>)> = match d.iterates.filter(|i| *i > 0)
    {
        Some(prev) => sqlx::query_as(
            "SELECT id, round, group_id, backlog_id FROM decisions WHERE id = ? AND project_id = ?",
        )
        .bind(prev)
        .bind(project)
        .fetch_optional(&mut **tx)
        .await?,
        None => None,
    };
    // Only an entry of the same project.
    let backlog: Option<i64> = match d.backlog_id.or(previous.and_then(|p| p.3)) {
        Some(entry) => {
            sqlx::query_scalar("SELECT id FROM backlog WHERE id = ? AND project_id = ?")
                .bind(entry)
                .bind(project)
                .fetch_optional(&mut **tx)
                .await?
        }
        None => None,
    };
    // A round's options take what the previous round's options of the same label did to the entry.
    let inherited: Vec<(String, String)> =
        match (previous, backlog) {
            (Some((prev, ..)), Some(_)) => sqlx::query_as(
                "SELECT label, effect FROM decision_options WHERE decision_id = ? AND effect <> ''",
            )
            .bind(prev)
            .fetch_all(&mut **tx)
            .await?,
            _ => Vec::new(),
        };
    let kickoff = d.purpose == "kickoff";
    let asker = asker_effects(&d.asked_by);
    let effect_of = |o: &NewOption| -> String {
        // A head's ruling at the round cap, or the part a restricted model refused: set by the core only, like the
        // decision about kept work.
        if d.ruling_task.is_some() {
            return if RULING_EFFECTS.contains(&o.effect.as_str())
                || REFUSAL_EFFECTS.contains(&o.effect.as_str())
            {
                o.effect.clone()
            } else {
                String::new()
            };
        }
        // The decision about kept work or a proposed song: set by the core only (`effect` never comes from outside).
        if let Some(effects) = asker {
            return if effects.contains(&o.effect.as_str()) {
                o.effect.clone()
            } else {
                String::new()
            };
        }
        if kickoff {
            return if KICKOFF_EFFECTS.contains(&o.effect.as_str()) {
                o.effect.clone()
            } else {
                String::new()
            };
        }
        if backlog.is_none() {
            return String::new();
        }
        if BACKLOG_EFFECTS.contains(&o.effect.as_str()) && !o.effect.is_empty() {
            return o.effect.clone();
        }
        inherited
            .iter()
            .find(|(label, _)| label.trim().to_lowercase() == o.label.trim().to_lowercase())
            .map(|(_, e)| e.clone())
            .unwrap_or_default()
    };
    let group = if d.group.trim().is_empty() {
        previous.and_then(|p| p.2)
    } else {
        sqlx::query("INSERT INTO decision_groups(project_id, title, created_at) VALUES (?, ?, ?) ON CONFLICT DO NOTHING")
            .bind(project)
            .bind(d.group.trim())
            .bind(now)
            .execute(&mut **tx)
            .await?;
        sqlx::query_scalar("SELECT id FROM decision_groups WHERE project_id = ? AND title = ?")
            .bind(project)
            .bind(d.group.trim())
            .fetch_optional(&mut **tx)
            .await?
    };
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO decisions(project_id, title, kind, group_id, context, round, previous_id, created_at, updated_at,
           asked_by, summary, recommendation, backlog_id, request_id, purpose, basis, ruling_task)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(project)
    .bind(d.title.trim())
    .bind(if DECISION_KINDS.contains(&d.kind.as_str()) || d.kind == PARITY {
        d.kind.as_str()
    } else {
        "product"
    })
    .bind(group)
    .bind(d.context.trim())
    .bind(previous.map(|p| p.1 + 1).unwrap_or(1))
    .bind(previous.map(|p| p.0))
    .bind(now)
    .bind(now)
    .bind(if d.asked_by.trim().is_empty() {
        "lead"
    } else {
        d.asked_by.trim()
    })
    .bind(d.summary.trim())
    .bind(d.recommendation.trim())
    .bind(backlog)
    .bind(d.request_id)
    .bind(if DECISION_PURPOSES.contains(&d.purpose.as_str()) {
        d.purpose.as_str()
    } else {
        ""
    })
    .bind(d.basis.trim())
    .bind(d.ruling_task)
    .fetch_one(&mut **tx)
    .await?;
    for (i, o) in d.options.iter().enumerate() {
        let effect = effect_of(o);
        // A yes to extra usage is the owner's alone: whoever asks never files it decided (the schema refuses it too).
        let decided = d.decided == Some(i) && !OWNER_ONLY_EFFECTS.contains(&effect.as_str());
        let option: i64 = sqlx::query_scalar(
            "INSERT INTO decision_options(decision_id, label, pros, cons, body, media, summary, recommended, effect)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(id)
        .bind(o.label.trim())
        .bind(o.pros.trim())
        .bind(o.cons.trim())
        .bind(o.body.trim())
        .bind(o.media.trim())
        .bind(o.summary.trim())
        .bind(o.recommended)
        .bind(effect)
        .fetch_one(&mut **tx)
        .await?;
        if decided {
            sqlx::query("UPDATE decisions SET state = 'decided', decided_by = 'murmuria', chosen = ? WHERE id = ?")
                .bind(option)
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
    }
    if d.kind != PARITY {
        let costs = d
            .options
            .iter()
            .any(|o| OWNER_ONLY_EFFECTS.contains(&effect_of(o).as_str()));
        tell_question(tx, project, id, d, costs).await?;
    }
    // A new round takes over the tasks the previous one blocked.
    if let Some((prev, ..)) = previous {
        sqlx::query("UPDATE tasks SET blocked_by_decision = ? WHERE blocked_by_decision = ?")
            .bind(id)
            .bind(prev)
            .execute(&mut **tx)
            .await?;
    }
    Ok(id)
}

/// The protocol's question of a new decision, and its answer when whoever asks settled it on the owner's behalf.
async fn tell_question(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    project: i64,
    id: i64,
    d: &NewDecision,
    costs: bool,
) -> Result<(), sqlx::Error> {
    let task = d.for_task.or(d.ruling_task);
    let department: Option<String> =
        sqlx::query_scalar("SELECT department FROM tasks WHERE id = ?")
            .bind(task)
            .fetch_optional(&mut **tx)
            .await?;
    let from = protocol::asker(d.asked_by.trim(), task, &department.unwrap_or_default());
    let settled = d.decided.is_some();
    let (decides, to) = match (settled, &from) {
        (false, _) => ("owner", Who::Owner),
        (true, Who::Head(_)) => ("head", from.clone()),
        (true, _) => ("direction", Who::Direction),
    };
    let recommended = d
        .options
        .iter()
        .position(|o| o.recommended)
        .map_or(0, |i| i + 1);
    let mut m = Msg::new(
        project,
        Kind::Question,
        from,
        to.clone(),
        json!({"blocks": protocol::yes(d.for_task.is_some()), "decides": decides, "options": d.options.len(),
            "recommended": recommended, "costs_money": protocol::yes(costs)}),
    )
    .decision(id)
    .request(d.request_id)
    .saying(&d.title);
    m.task = task;
    protocol::put(tx, &m).await?;
    if let Some(chosen) = d.decided {
        tell_answer(tx, project, id, to, chosen as i64 + 1).await?;
    }
    Ok(())
}

/// The protocol's answer to a decision's question: the option chosen (0: in words) and how many notes came with it.
async fn tell_answer(
    c: &mut sqlx::SqliteConnection,
    project: i64,
    decision: i64,
    from: Who,
    option: i64,
) -> Result<(), sqlx::Error> {
    let (comments, title): (i64, String) = sqlx::query_as(
        "SELECT (d.comment <> '') + (SELECT count(*) FROM decision_options o WHERE o.decision_id = d.id AND o.note <> ''),
                d.title
         FROM decisions d WHERE d.id = ?",
    )
    .bind(decision)
    .fetch_one(&mut *c)
    .await?;
    let to = from.clone();
    let m = Msg::new(
        project,
        Kind::Answer,
        from,
        to,
        json!({"option": option, "comments": comments}),
    )
    .decision(decision)
    .saying(&title);
    protocol::put(c, &m).await.map(|_| ())
}

/// How a batch of tasks is filed by [`insert_tasks`].
pub(crate) struct Filing<'a> {
    pub project: i64,
    /// The owner's words the tasks came from, kept as their `request`.
    pub owner_words: &'a str,
    /// Manual mode: the tasks are proposals the owner approves.
    pub manual: bool,
    /// Who filed them: `lead`, `direction` or `head`.
    pub created_by: &'a str,
    /// The request they are for.
    pub request_id: Option<i64>,
    pub now: i64,
}

/// File tasks inside a transaction and return their ids, in order: the one way tasks are filed. A task without a
/// title is skipped. Each goes in a department the project has (else none), after the existing tasks and the earlier
/// new ones it names; manual mode files them as proposals the owner approves.
pub(crate) async fn insert_tasks(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    filing: &Filing<'_>,
    tasks: &[NewTask],
) -> Result<Vec<i64>, sqlx::Error> {
    let &Filing {
        project,
        owner_words,
        manual,
        created_by,
        request_id,
        now,
    } = filing;
    let mut created: Vec<i64> = Vec::new();
    for task in tasks.iter().filter(|t| !t.title.trim().is_empty()) {
        // Only a department the project has: the house's or one of its own.
        let known: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM departments WHERE key = ? AND (project_id IS NULL OR project_id = ?))",
        )
        .bind(task.department.trim())
        .bind(project)
        .fetch_one(&mut **tx)
        .await?;
        let department = if known {
            task.department.trim().to_owned()
        } else {
            String::new()
        };
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO tasks(project_id, title, objective, done_when, request, size, department, created_by, stage,
                               created_at, updated_at, state_changed_at, request_id, owner_summary, value)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(project)
        .bind(task.title.trim())
        .bind(task.objective.trim())
        .bind(task.done_when.trim())
        .bind(owner_words)
        .bind(if ["small", "normal", "large"].contains(&task.size.as_str()) {
            task.size.as_str()
        } else {
            "normal"
        })
        .bind(&department)
        .bind(created_by)
        .bind(if manual { "proposed" } else { "queued" })
        .bind(now)
        .bind(now)
        .bind(now)
        .bind(request_id)
        .bind(task.owner_summary.trim())
        .bind(if crate::cards::VALUES.contains(&task.value.as_str()) {
            task.value.as_str()
        } else {
            ""
        })
        .fetch_one(&mut **tx)
        .await?;
        // Only earlier tasks of the same project: no cycles, no reach into another project.
        let earlier = task
            .after_new
            .iter()
            .filter_map(|n| usize::try_from(*n).ok()?.checked_sub(1))
            .filter_map(|i| created.get(i).copied());
        for before in task.after_tasks.iter().copied().chain(earlier) {
            sqlx::query(
                "INSERT OR IGNORE INTO task_dependencies(task_id, depends_on)
                 SELECT ?1, id FROM tasks WHERE id = ?2 AND project_id = ?3 AND id <> ?1",
            )
            .bind(id)
            .bind(before)
            .bind(project)
            .execute(&mut **tx)
            .await?;
        }
        created.push(id);
    }
    Ok(created)
}

pub const DOC_KINDS: &[&str] = &["maxim", "rule", "report", "note", "vision"];

/// A page of the project's documentation: a maxim or rule the agents follow, a report for the owner, or a note.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Doc {
    pub id: i64,
    pub project_id: i64,
    pub kind: String,
    pub title: String,
    pub body: String,
    /// Who wrote it: the owner ("user"), the lead, a role, or "claude".
    pub author: String,
    /// Only active maxims and rules reach the agents.
    pub active: bool,
    pub created_at: i64,
    pub updated_at: i64,
    /// Who wrote what the owner reads (see `Decision::written_by`).
    pub written_by: String,
    /// The starling's original report as JSON; empty when there was no draft.
    pub draft: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct NewDoc {
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub author: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct DocPatch {
    pub kind: Option<String>,
    pub title: Option<String>,
    pub body: Option<String>,
    pub active: Option<bool>,
}

pub trait DocStore: Clone + Send + Sync + 'static {
    fn docs(&self, project: i64) -> impl Future<Output = Result<Vec<Doc>, sqlx::Error>> + Send;
    fn add_doc(
        &self,
        project: i64,
        d: NewDoc,
    ) -> impl Future<Output = Result<Doc, sqlx::Error>> + Send;
    fn patch_doc(
        &self,
        id: i64,
        p: DocPatch,
    ) -> impl Future<Output = Result<Option<Doc>, sqlx::Error>> + Send;
    fn delete_doc(&self, id: i64) -> impl Future<Output = Result<Option<i64>, sqlx::Error>> + Send;
}

impl DocStore for Sqlite {
    async fn docs(&self, project: i64) -> Result<Vec<Doc>, sqlx::Error> {
        sqlx::query_as("SELECT * FROM docs WHERE project_id = ? AND drafting = 0 ORDER BY kind = 'report', updated_at DESC, id DESC")
            .bind(project)
            .fetch_all(&self.pool)
            .await
    }

    async fn add_doc(&self, project: i64, d: NewDoc) -> Result<Doc, sqlx::Error> {
        let now = now_ms();
        sqlx::query_as(
            "INSERT INTO docs(project_id, kind, title, body, author, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING *",
        )
        .bind(project)
        .bind(d.kind.trim())
        .bind(d.title.trim())
        .bind(d.body.trim())
        .bind(if d.author.trim().is_empty() {
            "user"
        } else {
            d.author.trim()
        })
        .bind(now)
        .bind(now)
        .fetch_one(&self.pool)
        .await
    }

    async fn patch_doc(&self, id: i64, p: DocPatch) -> Result<Option<Doc>, sqlx::Error> {
        sqlx::query_as(
            "UPDATE docs SET kind = coalesce(?, kind), title = coalesce(?, title), body = coalesce(?, body),
               active = coalesce(?, active), updated_at = ? WHERE id = ? RETURNING *",
        )
        .bind(p.kind.map(|k| k.trim().to_owned()))
        .bind(p.title.map(|t| t.trim().to_owned()))
        .bind(p.body)
        .bind(p.active)
        .bind(now_ms())
        .bind(id)
        .fetch_optional(&self.pool)
        .await
    }

    async fn delete_doc(&self, id: i64) -> Result<Option<i64>, sqlx::Error> {
        sqlx::query_scalar("DELETE FROM docs WHERE id = ? RETURNING project_id")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
    }
}

/// The owner's maxims and rules the project's agents follow: the active ones, as one line each.
pub async fn owner_rules(store: &impl DocStore, project: i64) -> Vec<String> {
    store
        .docs(project)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.active && (d.kind == "maxim" || d.kind == "rule"))
        .map(|d| {
            let body = d.body.trim();
            if body.is_empty() {
                d.title
            } else {
                format!("{}: {}", d.title, body.replace('\n', " "))
            }
        })
        .collect()
}

/// Decisions one by one: what the owner writes on them and new ones from agents or tools.
pub trait DecisionStore: Clone + Send + Sync + 'static {
    fn decision(
        &self,
        id: i64,
    ) -> impl Future<Output = Result<Option<Decision>, sqlx::Error>> + Send;
    fn add_decision(
        &self,
        project: i64,
        d: NewDecision,
    ) -> impl Future<Output = Result<Decision, sqlx::Error>> + Send;
    fn patch_option(
        &self,
        id: i64,
        starred: Option<bool>,
        note: Option<String>,
    ) -> impl Future<Output = Result<Option<DecisionOption>, sqlx::Error>> + Send;
    fn set_comment(
        &self,
        id: i64,
        comment: &str,
    ) -> impl Future<Output = Result<Option<Decision>, sqlx::Error>> + Send;
    fn feedback_sent(&self, id: i64) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// The owner answered in words without choosing: settled, with no option chosen.
    fn answer_freely(&self, id: i64) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// Opens the decision that accepts or drops a proposed backlog entry, linked to it. When one is open already,
    /// that one comes back instead (false: not created now). The context is built here from the entry.
    fn add_backlog_decision(
        &self,
        entry: i64,
        d: NewDecision,
        labels: &ContextLabels,
    ) -> impl Future<Output = Result<(Decision, bool), BacklogDecisionError>> + Send;
}

/// The words of a backlog decision's context, in the owner's language (the panel sends them).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct ContextLabels {
    /// The entry's kind, as the owner reads it.
    pub kind: String,
    pub trigger: String,
    pub comments: String,
    pub user: String,
    pub lead: String,
}

impl Default for ContextLabels {
    fn default() -> Self {
        Self {
            kind: String::new(),
            trigger: "When to revisit".into(),
            comments: "Comments".into(),
            user: "You".into(),
            lead: "Trina".into(),
        }
    }
}

/// The context of a backlog decision: the entry whole, with its comments, the oldest first.
pub fn backlog_context(e: &BacklogEntry, comments: &[BacklogComment], l: &ContextLabels) -> String {
    let kind = if l.kind.trim().is_empty() {
        e.kind.as_str()
    } else {
        l.kind.trim()
    };
    let mut parts = vec![format!("{} ({kind})", e.title.trim())];
    if !e.details.trim().is_empty() {
        parts.push(e.details.trim().to_owned());
    }
    if !e.trigger_note.trim().is_empty() {
        parts.push(format!("{}: {}", l.trigger.trim(), e.trigger_note.trim()));
    }
    if !comments.is_empty() {
        let mut c = format!("{}:", l.comments.trim());
        for comment in comments {
            let who = match comment.author.as_str() {
                "user" => l.user.trim(),
                "lead" => l.lead.trim(),
                other => other,
            };
            let day = jiff::Timestamp::from_millisecond(comment.created_at)
                .map(|t| t.strftime("%Y-%m-%d").to_string())
                .unwrap_or_default();
            c.push_str(&format!("\n- {who}, {day}: {}", comment.body.trim()));
        }
        parts.push(c);
    }
    parts.join("\n\n")
}

impl DecisionStore for Sqlite {
    async fn decision(&self, id: i64) -> Result<Option<Decision>, sqlx::Error> {
        let d: Option<Decision> = sqlx::query_as(concat!(
            decision_select!(),
            " WHERE d.id = ? AND d.drafting = 0"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(mut d) = d else { return Ok(None) };
        d.options =
            sqlx::query_as("SELECT * FROM decision_options WHERE decision_id = ? ORDER BY id")
                .bind(id)
                .fetch_all(&self.pool)
                .await?;
        d.blocks = blocked_tasks(&self.pool, None, Some(id))
            .await?
            .into_iter()
            .map(|(_, t)| t)
            .collect();
        Ok(Some(d))
    }

    async fn add_decision(&self, project: i64, d: NewDecision) -> Result<Decision, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let id = insert_decision(&mut tx, project, &d, now_ms()).await?;
        tx.commit().await?;
        self.decision(id).await?.ok_or(sqlx::Error::RowNotFound)
    }

    async fn patch_option(
        &self,
        id: i64,
        starred: Option<bool>,
        note: Option<String>,
    ) -> Result<Option<DecisionOption>, sqlx::Error> {
        sqlx::query_as(
            "UPDATE decision_options SET starred = coalesce(?, starred), note = coalesce(?, note)
             WHERE id = ? AND decision_id IN (SELECT id FROM decisions WHERE drafting = 0) RETURNING *",
        )
        .bind(starred)
        .bind(note)
        .bind(id)
        .fetch_optional(&self.pool)
        .await
    }

    async fn set_comment(&self, id: i64, comment: &str) -> Result<Option<Decision>, sqlx::Error> {
        let n = sqlx::query(
            "UPDATE decisions SET comment = ?, updated_at = ? WHERE id = ? AND drafting = 0",
        )
        .bind(comment)
        .bind(now_ms())
        .bind(id)
        .execute(&self.pool)
        .await?
        .rows_affected();
        if n == 0 {
            return Ok(None);
        }
        self.decision(id).await
    }

    async fn answer_freely(&self, id: i64) -> Result<(), sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let project: Option<i64> = sqlx::query_scalar(
            "UPDATE decisions SET state = 'decided', decided_by = 'owner', chosen = NULL, feedback_sent_at = ?,
               updated_at = ? WHERE id = ? RETURNING project_id",
        )
        .bind(now)
        .bind(now)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(project) = project {
            tell_answer(&mut tx, project, id, Who::Owner, 0).await?;
        }
        tx.commit().await
    }

    async fn add_backlog_decision(
        &self,
        entry: i64,
        mut d: NewDecision,
        labels: &ContextLabels,
    ) -> Result<(Decision, bool), BacklogDecisionError> {
        // Immediate: two clicks at once cannot both find no open decision and open two.
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let e: BacklogEntry = sqlx::query_as(concat!(backlog_select!(), " WHERE b.id = ?"))
            .bind(entry)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(BacklogDecisionError::NotFound)?;
        if let Some(open) = e.open_decision_id {
            tx.rollback().await?;
            let d = self.decision(open).await?.ok_or(sqlx::Error::RowNotFound)?;
            return Ok((d, false));
        }
        if e.state != "proposed" {
            return Err(BacklogDecisionError::NotProposed);
        }
        let comments: Vec<BacklogComment> = sqlx::query_as(
            "SELECT * FROM backlog_comments WHERE backlog_id = ? ORDER BY created_at, id",
        )
        .bind(entry)
        .fetch_all(&mut *tx)
        .await?;
        d.context = backlog_context(&e, &comments, labels);
        d.backlog_id = Some(entry);
        d.kind = "process".into();
        if d.asked_by.trim().is_empty() {
            d.asked_by = "user".into();
        }
        d.iterates = None;
        d.decided = None;
        let id = insert_decision(&mut tx, e.project_id, &d, now_ms()).await?;
        tx.commit().await?;
        let d = self.decision(id).await?.ok_or(sqlx::Error::RowNotFound)?;
        Ok((d, true))
    }

    async fn feedback_sent(&self, id: i64) -> Result<(), sqlx::Error> {
        let now = now_ms();
        sqlx::query("UPDATE decisions SET feedback_sent_at = ?, updated_at = ? WHERE id = ?")
            .bind(now)
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await
            .map(|_| ())
    }
}

/// What came of the owner sending a task back to the queue (reject or retry).
#[derive(Debug, Clone, PartialEq)]
pub enum Reopened {
    /// The task is back in the queue, as it is now.
    Done(Box<Task>),
    /// An agent is on it: nothing changed.
    Running,
    /// It waits for the owner's go-ahead (manual mode): nothing changed.
    Proposed,
    Missing,
}

/// What came of the owner setting a task's state.
#[derive(Debug, Clone, PartialEq)]
pub enum StateChange {
    /// The new state is set: the task as it is now.
    Set(Box<Task>),
    Missing,
    /// A done or cancelled task asked to go back to todo: nothing changed, since only retry brings it back.
    Finished,
}

/// Put a task that is not running back in the queue, in one transaction. The change is one statement conditioned on
/// the task not being working, so a claim that wins the race is never overwritten. The next round is capped at
/// `MAX_ROUNDS - 1`, so the task always gets at least one more pass before the round limit. Whatever held the task
/// is cleared (outcome, pause reason and time, blocking decision, what it was waiting for), so it starts clean.
async fn reopen(
    db: &Sqlite,
    id: i64,
    from_round_zero: bool,
    finding: Option<&str>,
) -> Result<Reopened, sqlx::Error> {
    let now = now_ms();
    // Immediate: it reads, then writes.
    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await?;
    let was: Option<String> = sqlx::query_scalar("SELECT state FROM tasks WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let task: Option<Task> = sqlx::query_as(
        "UPDATE tasks SET state = 'todo', stage = 'queued', outcome = '', pause_reason = '', paused_until = NULL,
           blocked_by_decision = NULL, waiting_for = '',
           review_round = CASE WHEN ?2 THEN 0 ELSE min(review_round + 1, ?3) END,
           -- Running a task again repeats its integration only when it failed or is pending; from round zero, with
           -- the owner's comment, or after it was integrated or kept, there is new work to do and integrate.
           integration = CASE WHEN ?2 OR ?5 OR integration IN ('integrated', 'kept') THEN '' ELSE integration END,
           main_sha = CASE WHEN integration = 'integrated' THEN '' ELSE main_sha END,
           integrated_at = CASE WHEN integration = 'integrated' THEN NULL ELSE integrated_at END,
           state_changed_at = ?4, updated_at = ?4
         WHERE id = ?1 AND state <> 'working' AND stage <> 'proposed' RETURNING *",
    )
    .bind(id)
    .bind(from_round_zero)
    .bind(crate::pipeline::MAX_ROUNDS - 1)
    .bind(now)
    .bind(finding.is_some())
    .fetch_optional(&mut *tx)
    .await?;
    let Some(task) = task else {
        let found: Option<(String, String)> =
            sqlx::query_as("SELECT state, stage FROM tasks WHERE id = ?")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        return Ok(match found {
            None => Reopened::Missing,
            Some((_, stage)) if stage == "proposed" => Reopened::Proposed,
            Some(_) => Reopened::Running,
        });
    };
    // A piece runs again from its head: the work orders it still had open are cancelled, so the head writes a new
    // batch (what its done orders delivered stays).
    if task.parent_id.is_none() {
        sqlx::query(
            "UPDATE tasks SET state = 'cancelled', blocked_by_decision = NULL, updated_at = ?2, state_changed_at = ?2
             WHERE parent_id = ?1 AND state NOT IN ('done', 'cancelled')",
        )
        .bind(id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    // A work order run again is worked again: a verdict given at its round cap is spent (a change parked for the
    // owner stays, and goes back into the worktree first), and every starling of its formation starts over on the
    // model it has now. A finished change no reviewer objects to is kept, so the order goes on from its checks: what
    // blocked it was something else (a call that failed, Vigía, which looks at it again before anyone works on it).
    sqlx::query(
        "UPDATE work_orders SET verdict = '', verdict_note = '', phase = '', start_sha = '' WHERE task_id = ?",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE order_members SET state = 'waiting', rounds = 0, turns = 0, summary = '', checks = '',
           commit_message = '', delivery = '', rebuttal = '', handoff = '', shared = '{}', patch = '', note = '',
           updated_at = ?2
         WHERE task_id = ?1 AND NOT (?3 AND kind = 'solo' AND state = 'done'
           AND NOT EXISTS (SELECT 1 FROM findings f
             WHERE f.task_id = ?1 AND f.state = 'open' AND f.source <> 'lookout'))",
    )
    .bind(id)
    .bind(now)
    .bind(was.as_deref() == Some("blocked") && !from_round_zero && finding.is_none())
    .execute(&mut *tx)
    .await?;
    if from_round_zero {
        sqlx::query("UPDATE findings SET state = 'deferred' WHERE task_id = ? AND state = 'open'")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(text) = finding {
        sqlx::query(
            "INSERT INTO findings(task_id, round, severity, text, created_at) VALUES (?, ?, 'blocking', ?, ?)",
        )
        .bind(id)
        .bind(task.review_round)
        .bind(text)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Reopened::Done(Box::new(task)))
}

pub trait WorkStore: Clone + Send + Sync + 'static {
    fn project_summaries(
        &self,
    ) -> impl Future<Output = Result<Vec<ProjectSummary>, sqlx::Error>> + Send;
    fn messages(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<Message>, sqlx::Error>> + Send;
    /// The project's latest message, if it has one.
    fn last_message(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Option<Message>, sqlx::Error>> + Send;
    fn add_message(
        &self,
        project: i64,
        author: &str,
        kind: &str,
        body: &str,
    ) -> impl Future<Output = Result<Message, sqlx::Error>> + Send;
    /// The lead's notice about a task, unless the last notice of that task has the same fingerprint: then nothing
    /// is posted and the result is `None`. One statement, so two callers never both post the same notice.
    fn add_task_notice(
        &self,
        project: i64,
        task: i64,
        body: &str,
        fingerprint: &str,
    ) -> impl Future<Output = Result<Option<Message>, sqlx::Error>> + Send;
    /// [`Self::add_task_notice`], unless any notice of that task has the same fingerprint, however many came after it.
    fn add_task_notice_once(
        &self,
        project: i64,
        task: i64,
        body: &str,
        fingerprint: &str,
    ) -> impl Future<Output = Result<Option<Message>, sqlx::Error>> + Send;
    /// The lead's notice about the whole project (no task), of `kind` (the start of its body, before the first
    /// `|`), unless the project's last notice of that kind has the same fingerprint: then nothing is posted and the
    /// result is `None`. One statement, so two callers never both post the same notice.
    fn add_project_notice(
        &self,
        project: i64,
        kind: &str,
        body: &str,
        fingerprint: &str,
    ) -> impl Future<Output = Result<Option<Message>, sqlx::Error>> + Send;
    /// What the project notices of `kind` said is over (a cap lifted): their fingerprints no longer hold back the
    /// next notice, so the next pause is announced even when it looks the same. The messages stay as they are.
    fn end_project_notices(
        &self,
        project: i64,
        kind: &str,
    ) -> impl Future<Output = Result<u64, sqlx::Error>> + Send;
    /// The user's messages the lead has not answered yet (sent after the lead's last message).
    fn unanswered(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<Message>, sqlx::Error>> + Send;
    fn projects_waiting_for_the_lead(
        &self,
    ) -> impl Future<Output = Result<Vec<i64>, sqlx::Error>> + Send;
    fn tasks(&self, project: i64) -> impl Future<Output = Result<Vec<Task>, sqlx::Error>> + Send;
    /// The owner sets a task's state. A done or cancelled task is never sent back to todo this way (one conditioned
    /// statement, so a task the pipeline finishes meanwhile is refused too): that goes through `retry_task`.
    fn set_task_state(
        &self,
        id: i64,
        state: &str,
    ) -> impl Future<Output = Result<StateChange, sqlx::Error>> + Send;
    /// The owner sends a task back to be built again with a comment, which becomes a blocking finding of the next
    /// round: the builder gets it with the other open findings, and it stays in the task's findings history.
    fn reject_task(
        &self,
        id: i64,
        comment: &str,
    ) -> impl Future<Output = Result<Reopened, sqlx::Error>> + Send;
    /// The owner runs a task again: from the next round, keeping its open findings, or from round 0, with its open
    /// findings closed as deferred.
    fn retry_task(
        &self,
        id: i64,
        from_round_zero: bool,
    ) -> impl Future<Output = Result<Reopened, sqlx::Error>> + Send;
    fn backlog(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<BacklogEntry>, sqlx::Error>> + Send;
    fn add_backlog(
        &self,
        project: i64,
        entry: NewBacklog,
        author: &str,
        state: &str,
    ) -> impl Future<Output = Result<BacklogEntry, sqlx::Error>> + Send;
    fn update_backlog(
        &self,
        id: i64,
        patch: BacklogPatch,
    ) -> impl Future<Output = Result<Option<BacklogEntry>, sqlx::Error>> + Send;
    fn backlog_entry(
        &self,
        id: i64,
    ) -> impl Future<Output = Result<Option<BacklogEntry>, sqlx::Error>> + Send;
    /// An entry's comments, the oldest first.
    fn backlog_comments(
        &self,
        backlog_id: i64,
    ) -> impl Future<Output = Result<Vec<BacklogComment>, sqlx::Error>> + Send;
    /// Adds a comment, trimmed; None when the entry does not exist.
    fn add_backlog_comment(
        &self,
        backlog_id: i64,
        body: &str,
        author: &str,
    ) -> impl Future<Output = Result<Option<BacklogComment>, sqlx::Error>> + Send;
    /// Every comment on the project's backlog, the oldest first.
    fn project_backlog_comments(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<BacklogComment>, sqlx::Error>> + Send;
    fn decisions(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<Decision>, sqlx::Error>> + Send;
    /// `by` is who decided: "owner", or "murmuria" when the owner left it to Murmuria's deciders.
    fn choose(
        &self,
        decision: i64,
        option: i64,
        by: &'static str,
    ) -> impl Future<Output = Result<Option<Decision>, sqlx::Error>> + Send;
    fn settings(
        &self,
        project: Option<i64>,
    ) -> impl Future<Output = Result<Vec<(String, Value)>, sqlx::Error>> + Send;
    fn set_setting(
        &self,
        project: Option<i64>,
        key: &str,
        value: Option<&Value>,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    fn lead_session(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Option<String>, sqlx::Error>> + Send;
    /// Store Trina's turn in one transaction; with its request, the request's number, whose direction job is
    /// queued in the same transaction.
    fn record_lead_turn(
        &self,
        turn: LeadTurn,
    ) -> impl Future<Output = Result<(Message, Option<i64>), sqlx::Error>> + Send;
    /// File tasks for the owner's words in one transaction and return their ids, in order: each in a department the
    /// project has (else none), after the existing tasks and the earlier new ones it names. Manual mode files them
    /// as proposals the owner approves.
    fn file_tasks(
        &self,
        project: i64,
        owner_words: &str,
        tasks: &[NewTask],
        manual: bool,
    ) -> impl Future<Output = Result<Vec<i64>, sqlx::Error>> + Send;
    /// Stores a run and returns its id.
    fn add_run(&self, run: Run) -> impl Future<Output = Result<i64, sqlx::Error>> + Send;
    /// The project's usage version: the id of its latest run, or 0 when it has none. One index seek, no sums.
    fn usage_version(&self, project: i64) -> impl Future<Output = Result<i64, sqlx::Error>> + Send;
    /// The project's runs summed by role and task, started in `[from, to)` (either end open when None).
    fn usage_rows(
        &self,
        project: i64,
        from: Option<i64>,
        to: Option<i64>,
    ) -> impl Future<Output = Result<Vec<UsageRow>, sqlx::Error>> + Send;
    /// The project's runs one by one, started in `[from, to)`, oldest first; with or without a task.
    fn usage_points(
        &self,
        project: i64,
        from: Option<i64>,
        to: Option<i64>,
    ) -> impl Future<Output = Result<Vec<UsagePoint>, sqlx::Error>> + Send;
    /// Every run of each of the project's tasks, summed by task. Tasks without runs are not in it.
    fn task_usage(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<(i64, UsageTotals)>, sqlx::Error>> + Send;
    /// The project's runs started in `[from, to)` summed by the department they worked for
    /// ([`crate::orders::run_department`]), the model and the request (the run's own, else its task's).
    fn usage_cells(
        &self,
        project: i64,
        from: Option<i64>,
        to: Option<i64>,
    ) -> impl Future<Output = Result<Vec<UsageCell>, sqlx::Error>> + Send;
    /// The starling runs of the project's orders started in `[from, to)` (a formation's seats and a lone starling,
    /// whose runs record no seat and are the order's first seat's), summed by task, the model and effort the head
    /// chose (the seat's first model, else the order's) and the model the runs used. The department is the one rule
    /// of [`crate::orders::run_department`].
    fn usage_chosen(
        &self,
        project: i64,
        from: Option<i64>,
        to: Option<i64>,
    ) -> impl Future<Output = Result<Vec<ChosenRow>, sqlx::Error>> + Send;
}

/// The sums of a group of runs, as the columns of `UsageTotals`. TOTAL keeps the cost a REAL.
macro_rules! usage_sums {
    () => {
        "COUNT(*) AS runs, COALESCE(SUM(tokens_in), 0) AS tokens_in,
         COALESCE(SUM(tokens_out), 0) AS tokens_out, COALESCE(SUM(tokens_cache), 0) AS tokens_cache,
         TOTAL(cost_usd) AS cost_usd, TOTAL(paid_usd) AS paid_usd, COALESCE(SUM(duration_ms), 0) AS duration_ms"
    };
}

const SUMMARY: &str = "SELECT p.*,
  (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.state = 'todo') AS todo,
  (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.state = 'todo' AND t.stage = 'proposed') AS proposed,
  (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.state = 'todo' AND t.pause_reason <> '') AS paused,
  (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.state = 'working') AS working,
  (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.state = 'blocked' AND t.blocked_by_decision IS NOT NULL) AS waiting,
  (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.state = 'blocked' AND t.blocked_by_decision IS NULL) AS blocked,
  (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.state = 'done') AS done,
  (SELECT count(*) FROM decisions d WHERE d.project_id = p.id AND d.state <> 'decided' AND d.kind <> 'parity'
     AND d.drafting = 0)
     AS pending_decisions,
  (SELECT count(*) FROM backlog b WHERE b.project_id = p.id AND b.state IN ('proposed', 'open', 'planned')
     AND b.audience = 'owner') AS open_backlog,
  max(p.updated_at,
      coalesce((SELECT max(m.created_at) FROM messages m WHERE m.project_id = p.id), 0),
      coalesce((SELECT max(t.updated_at) FROM tasks t WHERE t.project_id = p.id), 0)) AS last_activity
FROM projects p ORDER BY last_activity DESC";

/// The id of the project's latest run, or 0; served by the `runs_project_latest` index.
macro_rules! usage_version_sql {
    () => {
        "SELECT COALESCE((SELECT id FROM runs WHERE project_id = ? ORDER BY id DESC LIMIT 1), 0)"
    };
}
const USAGE_VERSION: &str = usage_version_sql!();

const UNANSWERED: &str ="SELECT * FROM messages WHERE project_id = ? AND author = 'user'
  AND id > coalesce((SELECT max(id) FROM messages WHERE project_id = ? AND author = 'lead' AND kind = 'text'), 0) ORDER BY id";

impl WorkStore for Sqlite {
    async fn project_summaries(&self) -> Result<Vec<ProjectSummary>, sqlx::Error> {
        sqlx::query_as(SUMMARY).fetch_all(&self.pool).await
    }

    async fn messages(&self, project: i64) -> Result<Vec<Message>, sqlx::Error> {
        sqlx::query_as("SELECT * FROM messages WHERE project_id = ? ORDER BY id")
            .bind(project)
            .fetch_all(&self.pool)
            .await
    }

    async fn last_message(&self, project: i64) -> Result<Option<Message>, sqlx::Error> {
        sqlx::query_as("SELECT * FROM messages WHERE project_id = ? ORDER BY id DESC LIMIT 1")
            .bind(project)
            .fetch_optional(&self.pool)
            .await
    }

    async fn add_message(
        &self,
        project: i64,
        author: &str,
        kind: &str,
        body: &str,
    ) -> Result<Message, sqlx::Error> {
        sqlx::query_as(
            "INSERT INTO messages(project_id, author, kind, body, created_at) VALUES (?, ?, ?, ?, ?) RETURNING *",
        )
        .bind(project)
        .bind(author)
        .bind(kind)
        .bind(body)
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await
    }

    async fn add_task_notice(
        &self,
        project: i64,
        task: i64,
        body: &str,
        fingerprint: &str,
    ) -> Result<Option<Message>, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let told: Option<Message> = sqlx::query_as(
            "INSERT INTO messages(project_id, author, kind, body, created_at, task_id, fingerprint)
             SELECT ?, 'lead', 'notice', ?, ?, ?, ?
             WHERE NOT EXISTS (
               SELECT 1 FROM messages
               WHERE id = (SELECT max(id) FROM messages WHERE task_id = ? AND kind = 'notice')
                 AND fingerprint = ?
             )
             RETURNING *",
        )
        .bind(project)
        .bind(body)
        .bind(now_ms())
        .bind(task)
        .bind(fingerprint)
        .bind(task)
        .bind(fingerprint)
        .fetch_optional(&mut *tx)
        .await?;
        if told.is_some() {
            protocol::tell_owner(&mut tx, project, Some(task), body).await?;
        }
        tx.commit().await?;
        Ok(told)
    }

    async fn add_task_notice_once(
        &self,
        project: i64,
        task: i64,
        body: &str,
        fingerprint: &str,
    ) -> Result<Option<Message>, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let told: Option<Message> = sqlx::query_as(
            "INSERT INTO messages(project_id, author, kind, body, created_at, task_id, fingerprint)
             SELECT ?1, 'lead', 'notice', ?2, ?3, ?4, ?5
             WHERE NOT EXISTS (
               SELECT 1 FROM messages WHERE task_id = ?4 AND kind = 'notice' AND fingerprint = ?5
             )
             RETURNING *",
        )
        .bind(project)
        .bind(body)
        .bind(now_ms())
        .bind(task)
        .bind(fingerprint)
        .fetch_optional(&mut *tx)
        .await?;
        if told.is_some() {
            protocol::tell_owner(&mut tx, project, Some(task), body).await?;
        }
        tx.commit().await?;
        Ok(told)
    }

    async fn add_project_notice(
        &self,
        project: i64,
        kind: &str,
        body: &str,
        fingerprint: &str,
    ) -> Result<Option<Message>, sqlx::Error> {
        // A prefix compared as text, not with LIKE: kinds such as `task_cap` hold its wildcard.
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let told: Option<Message> = sqlx::query_as(
            "INSERT INTO messages(project_id, author, kind, body, created_at, fingerprint)
             SELECT ?1, 'lead', 'notice', ?2, ?3, ?4
             WHERE NOT EXISTS (
               SELECT 1 FROM messages
               WHERE id = (SELECT max(id) FROM messages WHERE project_id = ?1 AND kind = 'notice'
                             AND substr(body, 1, length(?5)) = ?5)
                 AND fingerprint = ?4
             )
             RETURNING *",
        )
        .bind(project)
        .bind(body)
        .bind(now_ms())
        .bind(fingerprint)
        .bind(format!("{kind}|"))
        .fetch_optional(&mut *tx)
        .await?;
        if told.is_some() {
            protocol::tell_owner(&mut tx, project, None, body).await?;
        }
        tx.commit().await?;
        Ok(told)
    }

    async fn end_project_notices(&self, project: i64, kind: &str) -> Result<u64, sqlx::Error> {
        Ok(sqlx::query(
            "UPDATE messages SET fingerprint = NULL
             WHERE project_id = ?1 AND kind = 'notice' AND task_id IS NULL AND fingerprint IS NOT NULL
               AND substr(body, 1, length(?2)) = ?2",
        )
        .bind(project)
        .bind(format!("{kind}|"))
        .execute(&self.pool)
        .await?
        .rows_affected())
    }

    async fn unanswered(&self, project: i64) -> Result<Vec<Message>, sqlx::Error> {
        sqlx::query_as(UNANSWERED)
            .bind(project)
            .bind(project)
            .fetch_all(&self.pool)
            .await
    }

    async fn projects_waiting_for_the_lead(&self) -> Result<Vec<i64>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT p.id FROM projects p WHERE EXISTS (SELECT 1 FROM messages m WHERE m.project_id = p.id
               AND m.author = 'user' AND m.id > coalesce((SELECT max(id) FROM messages WHERE project_id = p.id AND author = 'lead' AND kind = 'text'), 0))",
        )
        .fetch_all(&self.pool)
        .await
    }

    async fn tasks(&self, project: i64) -> Result<Vec<Task>, sqlx::Error> {
        sqlx::query_as("SELECT * FROM tasks WHERE project_id = ? ORDER BY id")
            .bind(project)
            .fetch_all(&self.pool)
            .await
    }

    async fn set_task_state(&self, id: i64, state: &str) -> Result<StateChange, sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let task: Option<Task> = sqlx::query_as(
            "UPDATE tasks SET state = ?1, updated_at = ?2,
               state_changed_at = CASE WHEN state = ?1 THEN state_changed_at ELSE ?2 END,
               blocked_by_decision = CASE WHEN ?1 = 'blocked' THEN blocked_by_decision ELSE NULL END
             WHERE id = ?3 AND NOT (?1 = 'todo' AND state IN ('done', 'cancelled')) RETURNING *",
        )
        .bind(state)
        .bind(now)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(task) = task {
            crate::board::deliver_when_done(&mut tx, &task, now).await?;
            tx.commit().await?;
            return Ok(StateChange::Set(Box::new(task)));
        }
        tx.commit().await?;
        let found: Option<(String,)> = sqlx::query_as("SELECT state FROM tasks WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(match found {
            None => StateChange::Missing,
            Some(_) => StateChange::Finished,
        })
    }

    async fn reject_task(&self, id: i64, comment: &str) -> Result<Reopened, sqlx::Error> {
        let text = format!("Owner's comment: {}", comment.trim());
        reopen(self, id, false, Some(&text)).await
    }

    async fn retry_task(&self, id: i64, from_round_zero: bool) -> Result<Reopened, sqlx::Error> {
        reopen(self, id, from_round_zero, None).await
    }

    async fn backlog(&self, project: i64) -> Result<Vec<BacklogEntry>, sqlx::Error> {
        sqlx::query_as(concat!(
            backlog_select!(),
            " WHERE b.project_id = ? ORDER BY b.id DESC"
        ))
        .bind(project)
        .fetch_all(&self.pool)
        .await
    }

    async fn add_backlog(
        &self,
        project: i64,
        e: NewBacklog,
        author: &str,
        state: &str,
    ) -> Result<BacklogEntry, sqlx::Error> {
        let now = now_ms();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO backlog(project_id, kind, title, details, state, trigger_note, author, created_at, updated_at,
                                 audience, department)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9,
               iif(?7 IN ('user', 'lead'), 'owner', 'team'), coalesce(nullif(?10, ''), 'engineering'))
             RETURNING id",
        )
        .bind(project)
        .bind(e.kind)
        .bind(e.title.trim())
        .bind(e.details.trim())
        .bind(state)
        .bind(e.trigger_note.trim())
        .bind(author)
        .bind(now)
        .bind(now)
        .bind(e.department.trim())
        .fetch_one(&self.pool)
        .await?;
        self.backlog_entry(id)
            .await?
            .ok_or(sqlx::Error::RowNotFound)
    }

    async fn update_backlog(
        &self,
        id: i64,
        p: BacklogPatch,
    ) -> Result<Option<BacklogEntry>, sqlx::Error> {
        let updated: Option<i64> = sqlx::query_scalar(
            "UPDATE backlog SET kind = coalesce(?, kind), title = coalesce(?, title), details = coalesce(?, details),
               state = coalesce(?, state), trigger_note = coalesce(?, trigger_note), updated_at = ?
             WHERE id = ? RETURNING id",
        )
        .bind(p.kind)
        .bind(p.title.map(|t| t.trim().to_owned()))
        .bind(p.details)
        .bind(p.state)
        .bind(p.trigger_note)
        .bind(now_ms())
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        match updated {
            Some(id) => self.backlog_entry(id).await,
            None => Ok(None),
        }
    }

    async fn backlog_entry(&self, id: i64) -> Result<Option<BacklogEntry>, sqlx::Error> {
        sqlx::query_as(concat!(backlog_select!(), " WHERE b.id = ?"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await
    }

    async fn backlog_comments(&self, backlog_id: i64) -> Result<Vec<BacklogComment>, sqlx::Error> {
        sqlx::query_as(
            "SELECT * FROM backlog_comments WHERE backlog_id = ? ORDER BY created_at, id",
        )
        .bind(backlog_id)
        .fetch_all(&self.pool)
        .await
    }

    async fn add_backlog_comment(
        &self,
        backlog_id: i64,
        body: &str,
        author: &str,
    ) -> Result<Option<BacklogComment>, sqlx::Error> {
        sqlx::query_as(
            "INSERT INTO backlog_comments(backlog_id, body, author, created_at)
             SELECT id, ?, ?, ? FROM backlog WHERE id = ? RETURNING *",
        )
        .bind(body.trim())
        .bind(author)
        .bind(now_ms())
        .bind(backlog_id)
        .fetch_optional(&self.pool)
        .await
    }

    async fn project_backlog_comments(
        &self,
        project: i64,
    ) -> Result<Vec<BacklogComment>, sqlx::Error> {
        sqlx::query_as(
            "SELECT c.* FROM backlog_comments c JOIN backlog b ON b.id = c.backlog_id
             WHERE b.project_id = ? ORDER BY c.created_at, c.id",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await
    }

    async fn decisions(&self, project: i64) -> Result<Vec<Decision>, sqlx::Error> {
        let mut all: Vec<Decision> = sqlx::query_as(concat!(
            decision_select!(),
            " WHERE d.project_id = ? AND d.drafting = 0 ORDER BY d.state = 'decided', d.id DESC"
        ))
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        let options: Vec<DecisionOption> = sqlx::query_as(
            "SELECT o.* FROM decision_options o JOIN decisions d ON d.id = o.decision_id WHERE d.project_id = ? ORDER BY o.id",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        let blocked = blocked_tasks(&self.pool, Some(project), None).await?;
        for d in &mut all {
            d.options = options
                .iter()
                .filter(|o| o.decision_id == d.id)
                .cloned()
                .collect();
            d.blocks = blocked
                .iter()
                .filter(|(id, _)| *id == d.id)
                .map(|(_, t)| t.clone())
                .collect();
        }
        Ok(all)
    }

    /// Choosing an option of a backlog decision also does what that option says to the entry, in the same
    /// transaction: while the entry is proposed, or still where an earlier choice of this decision left it.
    async fn choose(
        &self,
        decision: i64,
        option: i64,
        by: &'static str,
    ) -> Result<Option<Decision>, sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        // Where the option chosen before (if any) left the entry.
        let before: Option<String> = sqlx::query_scalar(
            "SELECT CASE o.effect WHEN '' THEN 'proposed' ELSE o.effect END
             FROM decisions d JOIN decision_options o ON o.id = d.chosen WHERE d.id = ?",
        )
        .bind(decision)
        .fetch_optional(&mut *tx)
        .await?;
        let updated = sqlx::query_as::<_, (i64, Option<i64>)>(
            "UPDATE decisions SET state = 'decided', decided_by = ?, chosen = ?, updated_at = ?
             WHERE id = ? AND drafting = 0
               AND EXISTS (SELECT 1 FROM decision_options WHERE id = ? AND decision_id = ?)
             RETURNING project_id, backlog_id",
        )
        .bind(by)
        .bind(option)
        .bind(now)
        .bind(decision)
        .bind(option)
        .bind(decision)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((_, Some(entry))) = updated {
            sqlx::query(
                "UPDATE backlog SET updated_at = ?1,
                   state = (SELECT CASE effect WHEN '' THEN 'proposed' ELSE effect END FROM decision_options WHERE id = ?2)
                 WHERE id = ?3 AND (state = 'proposed' OR state = ?4)
                   AND state <> (SELECT CASE effect WHEN '' THEN 'proposed' ELSE effect END FROM decision_options WHERE id = ?2)",
            )
            .bind(now)
            .bind(option)
            .bind(entry)
            .bind(before.as_deref().unwrap_or("proposed"))
            .execute(&mut *tx)
            .await?;
        }
        if let Some((project, _)) = updated {
            let place: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM decision_options WHERE decision_id = ? AND id <= ?",
            )
            .bind(decision)
            .bind(option)
            .fetch_one(&mut *tx)
            .await?;
            let from = if by == "owner" {
                Who::Owner
            } else {
                Who::Murmuria
            };
            tell_answer(&mut tx, project, decision, from, place).await?;
        }
        tx.commit().await?;
        let updated = updated.map(|(project, _)| project);
        match updated {
            Some(project) => Ok(self
                .decisions(project)
                .await?
                .into_iter()
                .find(|d| d.id == decision)),
            None => Ok(None),
        }
    }

    async fn settings(&self, project: Option<i64>) -> Result<Vec<(String, Value)>, sqlx::Error> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT key, value FROM settings WHERE coalesce(project_id, 0) = coalesce(?, 0)",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(k, v)| serde_json::from_str(&v).ok().map(|v| (k, v)))
            .collect())
    }

    async fn set_setting(
        &self,
        project: Option<i64>,
        key: &str,
        value: Option<&Value>,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "DELETE FROM settings WHERE coalesce(project_id, 0) = coalesce(?, 0) AND key = ?",
        )
        .bind(project)
        .bind(key)
        .execute(&mut *tx)
        .await?;
        if let Some(v) = value {
            sqlx::query(
                "INSERT INTO settings(project_id, key, value, updated_at) VALUES (?, ?, ?, ?)",
            )
            .bind(project)
            .bind(key)
            .bind(v.to_string())
            .bind(now_ms())
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await
    }

    async fn lead_session(&self, project: i64) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT session_id FROM lead_sessions WHERE project_id = ?")
            .bind(project)
            .fetch_optional(&self.pool)
            .await
    }

    async fn file_tasks(
        &self,
        project: i64,
        owner_words: &str,
        tasks: &[NewTask],
        manual: bool,
    ) -> Result<Vec<i64>, sqlx::Error> {
        // It reads before it writes: take the write lock first, or a writer that commits in between fails it as busy.
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let filing = Filing {
            project,
            owner_words,
            manual,
            created_by: "lead",
            request_id: None,
            now: now_ms(),
        };
        let created = insert_tasks(&mut tx, &filing, tasks).await?;
        tx.commit().await?;
        Ok(created)
    }

    async fn record_lead_turn(&self, t: LeadTurn) -> Result<(Message, Option<i64>), sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        for e in &t.backlog {
            if !BACKLOG_KINDS.contains(&e.kind.as_str()) || e.title.trim().is_empty() {
                continue;
            }
            sqlx::query(
                "INSERT INTO backlog(project_id, kind, title, details, state, trigger_note, author, created_at, updated_at)
                 VALUES (?, ?, ?, ?, 'open', ?, 'lead', ?, ?)",
            )
            .bind(t.project_id)
            .bind(&e.kind)
            .bind(e.title.trim())
            .bind(e.details.trim())
            .bind(e.trigger_note.trim())
            .bind(now)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        let mut asked: Vec<i64> = Vec::new();
        for d in &t.decisions {
            if d.options.len() < 2 || d.title.trim().is_empty() {
                continue;
            }
            asked.push(insert_decision(&mut tx, t.project_id, d, now).await?);
        }
        if let Some(session) = &t.session_id {
            sqlx::query(
                "INSERT INTO lead_sessions(project_id, session_id, updated_at) VALUES (?, ?, ?)
                 ON CONFLICT(project_id) DO UPDATE SET session_id = excluded.session_id, updated_at = excluded.updated_at",
            )
            .bind(t.project_id)
            .bind(session)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        let message: Message = sqlx::query_as(
            "INSERT INTO messages(project_id, author, kind, body, created_at) VALUES (?, 'lead', 'text', ?, ?) RETURNING *",
        )
        .bind(t.project_id)
        .bind(t.reply.trim())
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        // The request rides on the reply, whose receipt shows it; what Trina learned comes with it.
        // Project direction takes the request in the same transaction: it is never stored without its job.
        let number = match &t.request {
            Some(r) => {
                let (id, number) = crate::requests::insert_request(
                    &mut tx,
                    t.project_id,
                    r,
                    Some(message.id),
                    &t.used_terms,
                )
                .await?;
                crate::direction::store::enqueue_in(&mut tx, id, "plan", "", None).await?;
                if let Some(f) = &t.fallback {
                    sqlx::query(
                        "UPDATE requests SET fallback = 'trina', fallback_model = ?, fallback_reason = ? WHERE id = ?",
                    )
                    .bind(&f.model)
                    .bind(&f.reason)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                    // The owner sees which model coordinates the request, once: it is a new request, so no
                    // earlier notice can be the same.
                    sqlx::query(
                        "INSERT INTO messages(project_id, author, kind, body, created_at, fingerprint)
                         VALUES (?, 'lead', 'notice', ?, ?, ?)",
                    )
                    .bind(t.project_id)
                    .bind(format!(
                        "fallback|{number}|trina|{}|{}",
                        notice_part(&f.label),
                        crate::requests::notice_title(&r.owner_title, &r.title)
                    ))
                    .bind(now)
                    .bind(number.to_string())
                    .execute(&mut *tx)
                    .await?;
                }
                Some(number)
            }
            None => None,
        };
        crate::requests::learn_terms(&mut tx, t.project_id, number, &t.terms).await?;
        // Each decision also shows in the chat, after the reply, so it can be answered there.
        for id in asked {
            sqlx::query(
                "INSERT INTO messages(project_id, author, kind, body, created_at) VALUES (?, 'lead', 'notice', ?, ?)",
            )
            .bind(t.project_id)
            .bind(format!("decision|{id}"))
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok((message, number))
    }

    async fn add_run(&self, r: Run) -> Result<i64, sqlx::Error> {
        sqlx::query(
            "INSERT INTO runs(project_id, task_id, role, provider, model, effort, tokens_in, tokens_out, tokens_cache,
               cost_usd, duration_ms, ok, note, started_at, outcome, digest, request_id, escalated_from, member,
               rerouted_from, paid_usd, extra_grant_id, brief_chars, passed_chars)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(r.project_id)
        .bind(r.task_id)
        .bind(r.role)
        .bind(r.provider)
        .bind(r.model)
        .bind(r.effort)
        .bind(r.tokens_in)
        .bind(r.tokens_out)
        .bind(r.tokens_cache)
        .bind(r.cost_usd)
        .bind(r.duration_ms)
        .bind(r.ok)
        .bind(r.note)
        .bind(r.started_at)
        .bind(r.outcome)
        .bind(r.digest)
        .bind(r.request_id)
        .bind(r.escalated_from)
        .bind(r.member)
        .bind(r.rerouted_from)
        .bind(r.paid_usd)
        .bind(r.extra_grant_id)
        .bind(r.brief_chars)
        .bind(r.passed_chars)
        .execute(&self.pool)
        .await
        .map(|done| done.last_insert_rowid())
    }

    async fn usage_version(&self, project: i64) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(USAGE_VERSION)
            .bind(project)
            .fetch_one(&self.pool)
            .await
    }

    async fn usage_rows(
        &self,
        project: i64,
        from: Option<i64>,
        to: Option<i64>,
    ) -> Result<Vec<UsageRow>, sqlx::Error> {
        sqlx::query_as(concat!(
            "SELECT role, task_id, ",
            usage_sums!(),
            " FROM runs
             WHERE project_id = ?1 AND (?2 IS NULL OR started_at >= ?2) AND (?3 IS NULL OR started_at < ?3)
             GROUP BY role, task_id"
        ))
        .bind(project)
        .bind(from)
        .bind(to)
        .fetch_all(&self.pool)
        .await
    }

    async fn usage_points(
        &self,
        project: i64,
        from: Option<i64>,
        to: Option<i64>,
    ) -> Result<Vec<UsagePoint>, sqlx::Error> {
        sqlx::query_as(
            "SELECT started_at, 1 AS runs, tokens_in, tokens_out, tokens_cache, cost_usd, paid_usd, duration_ms
             FROM runs
             WHERE project_id = ?1 AND (?2 IS NULL OR started_at >= ?2) AND (?3 IS NULL OR started_at < ?3)
             ORDER BY started_at, id",
        )
        .bind(project)
        .bind(from)
        .bind(to)
        .fetch_all(&self.pool)
        .await
    }

    async fn task_usage(&self, project: i64) -> Result<Vec<(i64, UsageTotals)>, sqlx::Error> {
        let rows: Vec<UsageRow> = sqlx::query_as(concat!(
            "SELECT '' AS role, task_id, ",
            usage_sums!(),
            " FROM runs WHERE project_id = ? AND task_id IS NOT NULL GROUP BY task_id"
        ))
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| Some((r.task_id?, r.totals)))
            .collect())
    }

    async fn usage_cells(
        &self,
        project: i64,
        from: Option<i64>,
        to: Option<i64>,
    ) -> Result<Vec<UsageCell>, sqlx::Error> {
        // The inner select gives the sums the plain column names of `runs`.
        sqlx::query_as(concat!(
            "SELECT department, provider, model, request_id, request_number, request_title, ",
            usage_sums!(),
            " FROM (
               SELECT ",
            crate::orders::run_department!("?4"),
            " AS department, r.provider, r.model,
                      q.id AS request_id, q.number AS request_number, q.owner_title AS request_title,
                      r.tokens_in, r.tokens_out, r.tokens_cache, r.cost_usd, r.paid_usd, r.duration_ms
               FROM runs r
               LEFT JOIN tasks t ON t.id = r.task_id
               LEFT JOIN work_orders w ON w.task_id = r.task_id
               LEFT JOIN tasks p ON p.id = w.piece_id
               LEFT JOIN requests q ON q.id = COALESCE(r.request_id, t.request_id)
               WHERE r.project_id = ?1 AND (?2 IS NULL OR r.started_at >= ?2) AND (?3 IS NULL OR r.started_at < ?3)
             )
             GROUP BY department, provider, model, request_id, request_number, request_title"
        ))
        .bind(project)
        .bind(from)
        .bind(to)
        .bind(crate::orders::DEFAULT_DEPARTMENT)
        .fetch_all(&self.pool)
        .await
    }

    async fn usage_chosen(
        &self,
        project: i64,
        from: Option<i64>,
        to: Option<i64>,
    ) -> Result<Vec<ChosenRow>, sqlx::Error> {
        sqlx::query_as(concat!(
            "SELECT department, task_id, chosen_model, chosen_effort, provider, model,
                    SUM(escalated) AS escalated, SUM(rerouted) AS rerouted, ",
            usage_sums!(),
            " FROM (
               SELECT ",
            crate::orders::run_department!("?4"),
            " AS department, r.task_id,
                      COALESCE(NULLIF(m.first_model, ''), w.model) AS chosen_model, w.effort AS chosen_effort,
                      r.provider, r.model,
                      CASE WHEN r.escalated_from <> '' THEN 1 ELSE 0 END AS escalated,
                      CASE WHEN r.rerouted_from <> '' THEN 1 ELSE 0 END AS rerouted,
                      r.tokens_in, r.tokens_out, r.tokens_cache, r.cost_usd, r.paid_usd, r.duration_ms
               FROM runs r
               JOIN work_orders w ON w.task_id = r.task_id
               JOIN tasks t ON t.id = r.task_id
               LEFT JOIN tasks p ON p.id = w.piece_id
               -- A lone starling's runs (its builds and its fix rounds, where it moves up a model) record no seat:
               -- they are the order's first seat's.
               LEFT JOIN order_members m ON m.task_id = r.task_id AND m.slot = COALESCE(r.member,
                   (SELECT MIN(m2.slot) FROM order_members m2 WHERE m2.task_id = r.task_id))
               WHERE r.project_id = ?1 AND (r.member IS NOT NULL OR r.role = 'starling')
                 AND (?2 IS NULL OR r.started_at >= ?2) AND (?3 IS NULL OR r.started_at < ?3)
             )
             GROUP BY department, task_id, chosen_model, chosen_effort, provider, model"
        ))
        .bind(project)
        .bind(from)
        .bind(to)
        .bind(crate::orders::DEFAULT_DEPARTMENT)
        .fetch_all(&self.pool)
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::store;
    use crate::db::{NewProject, ProjectStore};
    use serde_json::json;

    async fn project(db: &Sqlite, name: &str) -> i64 {
        db.create_project(NewProject {
            name: name.into(),
            description: String::new(),
            folder: None,
        })
        .await
        .unwrap()
        .id
    }

    #[test]
    fn a_text_too_long_ends_where_a_reader_would_end_it() {
        assert_eq!(clip("  Cabe entero. ", 40), "Cabe entero.");
        // The last whole sentence, when it keeps half of it at least.
        assert_eq!(
            clip(
                "Ya se guardan solos. Quedan fuera los adjuntos temporales",
                40
            ),
            "Ya se guardan solos."
        );
        // A dot inside a number ends nothing, and neither does a sentence that would leave too little.
        assert_eq!(
            clip("Sí. Ocupa 3.5 GB (los adjuntos temporales y copias)", 36),
            "Sí. Ocupa 3.5 GB (los adjuntos…"
        );
        // Whole characters, never more than asked for.
        assert_eq!(clip("ñandú ñandú", 8), "ñandú…");
        assert_eq!(clip("ñññññññññññ", 4), "ññññ");
        for max in 1..60 {
            let text =
                "Diana pone primero «Avisos». Después «El tablero» y al final «Solo el móvil».";
            assert!(clip(text, max).chars().count() <= max);
        }
    }

    #[tokio::test]
    async fn a_lead_turn_writes_its_reply_request_glossary_backlog_and_decisions_together() {
        use crate::requests::{NewPoint, NewRequest, NewTerm, RequestStore, fit, fit_terms};
        let (db, dir) = store("work-turn").await;
        let p = project(&db, "Alpha").await;
        let words = "Build the login, the «portal» for my clients";
        db.add_message(p, "user", "text", words).await.unwrap();
        assert_eq!(db.projects_waiting_for_the_lead().await.unwrap(), vec![p]);
        assert_eq!(db.unanswered(p).await.unwrap().len(), 1);
        let request = fit(
            &NewRequest {
                title: "Login".into(),
                owner_title: "Login".into(),
                points: vec![NewPoint {
                    kind: "must".into(),
                    text: "A login form".into(),
                    quotes: vec!["Build the login".into()],
                    ..Default::default()
                }],
                ..Default::default()
            },
            words,
            &[],
        );
        let terms = fit_terms(
            &[NewTerm {
                term: "portal".into(),
                meaning: "the clients' area".into(),
            }],
            words,
        );
        let (reply, number) = db
            .record_lead_turn(LeadTurn {
                project_id: p,
                reply: "On it.".into(),
                owner_words: words.into(),
                request,
                terms,
                backlog: vec![
                    NewBacklog {
                        department: String::new(),
                        kind: "improvement".into(),
                        title: "Remember me".into(),
                        details: String::new(),
                        trigger_note: String::new(),
                    },
                    NewBacklog {
                        department: String::new(),
                        kind: "nonsense".into(),
                        title: "Ignored".into(),
                        details: String::new(),
                        trigger_note: String::new(),
                    },
                ],
                decisions: vec![NewDecision {
                    title: "Password rules".into(),
                    options: vec![
                        NewOption {
                            label: "Strict".into(),
                            pros: String::new(),
                            cons: String::new(),
                            ..Default::default()
                        },
                        NewOption {
                            label: "Loose".into(),
                            pros: String::new(),
                            cons: String::new(),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                }],
                session_id: Some("s-1".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(db.unanswered(p).await.unwrap().is_empty());
        assert!(db.projects_waiting_for_the_lead().await.unwrap().is_empty());
        assert_eq!(db.lead_session(p).await.unwrap().as_deref(), Some("s-1"));
        assert!(db.tasks(p).await.unwrap().is_empty(), "Trina files no task");
        assert_eq!(number, Some(1));
        // The request is handed to Project direction with it: its job was queued in the same transaction.
        let jobs: Vec<(String, Option<i64>)> = sqlx::query_as(
            "SELECT j.kind, j.done_at FROM direction_jobs j JOIN requests r ON r.id = j.request_id
             WHERE r.project_id = ? AND r.number = 1",
        )
        .bind(p)
        .fetch_all(&db.pool)
        .await
        .unwrap();
        assert_eq!(jobs, [("plan".to_owned(), None)]);
        let requests = db.requests(p).await.unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            (requests[0].code.as_str(), requests[0].message_id),
            ("R-1", Some(reply.id))
        );
        let r = db.request(p, 1).await.unwrap().unwrap();
        assert_eq!(r.original, words);
        assert_eq!(r.points[0].sources[0].text, "Build the login");
        let g = db.glossary(p).await.unwrap();
        assert_eq!((g[0].term.as_str(), g[0].learned_in), ("portal", Some(1)));
        assert_eq!(db.backlog(p).await.unwrap().len(), 1);
        let d = db.decisions(p).await.unwrap();
        assert_eq!((d.len(), d[0].options.len()), (1, 2));
        let chosen = db
            .choose(d[0].id, d[0].options[1].id, "owner")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (chosen.state.as_str(), chosen.chosen),
            ("decided", Some(d[0].options[1].id))
        );
        assert_eq!(chosen.decided_by.as_deref(), Some("owner"));
        // Left to Murmuria: the same choice, on record as Murmuria's.
        let again = db
            .choose(d[0].id, d[0].options[0].id, "murmuria")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(again.decided_by.as_deref(), Some("murmuria"));
        db.choose(d[0].id, d[0].options[1].id, "owner")
            .await
            .unwrap();
        assert!(db.choose(d[0].id, 9999, "owner").await.unwrap().is_none());
        let s = &db.project_summaries().await.unwrap()[0];
        assert_eq!((s.todo, s.pending_decisions, s.open_backlog), (0, 0, 1));
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn filed_tasks_keep_the_owners_words_known_departments_and_their_order() {
        let (db, dir) = store("work-file-tasks").await;
        let p = project(&db, "Alpha").await;
        let ids = db
            .file_tasks(
                p,
                "Build the login",
                &[
                    NewTask {
                        title: "Login form".into(),
                        objective: "A form".into(),
                        size: "huge".into(),
                        department: "engineering".into(),
                        ..Default::default()
                    },
                    NewTask {
                        title: "  ".into(),
                        ..Default::default()
                    },
                    NewTask {
                        title: "Copy".into(),
                        department: "frontend".into(),
                        after_new: vec![1, 2, 9],
                        ..Default::default()
                    },
                ],
                true,
            )
            .await
            .unwrap();
        assert_eq!(ids.len(), 2);
        let tasks = db.tasks(p).await.unwrap();
        let first = tasks.iter().find(|t| t.id == ids[0]).unwrap();
        let second = tasks.iter().find(|t| t.id == ids[1]).unwrap();
        assert_eq!(first.request, "Build the login");
        assert_eq!(
            (
                first.size.as_str(),
                first.department.as_str(),
                first.stage.as_str()
            ),
            ("normal", "engineering", "proposed")
        );
        assert_eq!(second.department, "", "an unknown department is dropped");
        let deps: Vec<i64> =
            sqlx::query_scalar("SELECT depends_on FROM task_dependencies WHERE task_id = ?")
                .bind(ids[1])
                .fetch_all(&db.pool)
                .await
                .unwrap();
        assert_eq!(deps, [ids[0]]);
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn settings_are_stored_per_layer_and_cleared() {
        let (db, dir) = store("work-settings").await;
        let p = project(&db, "Alpha").await;
        db.set_setting(None, "tools.installs", Some(&json!("never")))
            .await
            .unwrap();
        db.set_setting(Some(p), "tools.installs", Some(&json!("allowed")))
            .await
            .unwrap();
        db.set_setting(Some(p), "tools.installs", Some(&json!("ask")))
            .await
            .unwrap();
        assert_eq!(
            db.settings(Some(p)).await.unwrap(),
            vec![("tools.installs".to_owned(), json!("ask"))]
        );
        assert_eq!(
            db.settings(None).await.unwrap(),
            vec![("tools.installs".to_owned(), json!("never"))]
        );
        db.set_setting(Some(p), "tools.installs", None)
            .await
            .unwrap();
        assert!(db.settings(Some(p)).await.unwrap().is_empty());
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn backlog_entries_can_be_proposed_accepted_and_edited() {
        let (db, dir) = store("work-backlog").await;
        let p = project(&db, "Alpha").await;
        let e = db
            .add_backlog(
                p,
                NewBacklog {
                    department: String::new(),
                    kind: "bug".into(),
                    title: "Flaky test".into(),
                    details: String::new(),
                    trigger_note: String::new(),
                },
                "head_review",
                "proposed",
            )
            .await
            .unwrap();
        assert_eq!(e.state, "proposed");
        let open = db
            .update_backlog(
                e.id,
                BacklogPatch {
                    state: Some("open".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (open.state.as_str(), open.title.as_str()),
            ("open", "Flaky test")
        );
        assert!(
            db.update_backlog(
                e.id,
                BacklogPatch {
                    state: Some("whenever".into()),
                    ..Default::default()
                }
            )
            .await
            .is_err()
        );
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    fn backlog_decision() -> NewDecision {
        let option = |label: &str, effect: &str| NewOption {
            label: label.into(),
            pros: "p".into(),
            cons: "c".into(),
            effect: effect.into(),
            ..Default::default()
        };
        NewDecision {
            title: "Accept it?".into(),
            group: "Ideas".into(),
            options: vec![
                option("Accept", "planned"),
                option("Drop", "dropped"),
                option("Later", ""),
            ],
            ..Default::default()
        }
    }

    async fn proposed(db: &Sqlite, p: i64, title: &str) -> BacklogEntry {
        db.add_backlog(
            p,
            NewBacklog {
                department: String::new(),
                kind: "idea".into(),
                title: title.into(),
                details: "Some details".into(),
                trigger_note: "after v1".into(),
            },
            "starling",
            "proposed",
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn a_backlog_decision_moves_its_entry_by_the_chosen_option_and_stays_linked() {
        let (db, dir) = store("work-backlog-decision").await;
        let p = project(&db, "Alpha").await;
        for (pick, state) in [(0, "planned"), (1, "dropped"), (2, "proposed")] {
            let e = proposed(&db, p, &format!("Entry {pick}")).await;
            assert_eq!((e.open_decision_id, e.last_decision_id), (None, None));
            db.add_backlog_comment(e.id, "Seen in the board", "user")
                .await
                .unwrap();
            let (d, created) = db
                .add_backlog_decision(e.id, backlog_decision(), &ContextLabels::default())
                .await
                .unwrap();
            assert!(created);
            assert_eq!(d.backlog_id, Some(e.id));
            assert_eq!(
                (d.kind.as_str(), d.group_title.as_deref()),
                ("process", Some("Ideas"))
            );
            assert!(d.context.contains("Some details"), "{}", d.context);
            assert!(d.context.contains("When to revisit: after v1"));
            assert!(d.context.contains("- You, "));
            assert!(d.context.ends_with(": Seen in the board"));
            let effects: Vec<&str> = d.options.iter().map(|o| o.effect.as_str()).collect();
            assert_eq!(effects, ["planned", "dropped", ""]);
            // Asking again gives the same open decision back.
            let (again, created) = db
                .add_backlog_decision(e.id, backlog_decision(), &ContextLabels::default())
                .await
                .unwrap();
            assert_eq!((again.id, created), (d.id, false));
            let open = db.backlog_entry(e.id).await.unwrap().unwrap();
            assert_eq!(
                (open.state.as_str(), open.open_decision_id),
                ("proposed", Some(d.id))
            );
            db.choose(d.id, d.options[pick].id, "owner")
                .await
                .unwrap()
                .unwrap();
            let after = db.backlog_entry(e.id).await.unwrap().unwrap();
            assert_eq!(
                (
                    after.state.as_str(),
                    after.open_decision_id,
                    after.last_decision_id
                ),
                (state, None, Some(d.id))
            );
        }
        // Choosing another option of the same decision moves the entry it had moved.
        let e = proposed(&db, p, "Changed mind").await;
        let (d, _) = db
            .add_backlog_decision(e.id, backlog_decision(), &ContextLabels::default())
            .await
            .unwrap();
        db.choose(d.id, d.options[0].id, "owner").await.unwrap();
        db.choose(d.id, d.options[1].id, "owner").await.unwrap();
        assert_eq!(
            db.backlog_entry(e.id).await.unwrap().unwrap().state,
            "dropped"
        );
        // An entry no longer proposed takes no new decision, and one moved by hand is not moved back.
        assert!(matches!(
            db.add_backlog_decision(e.id, backlog_decision(), &ContextLabels::default())
                .await,
            Err(BacklogDecisionError::NotProposed)
        ));
        db.update_backlog(
            e.id,
            BacklogPatch {
                state: Some("open".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        db.choose(d.id, d.options[0].id, "owner").await.unwrap();
        assert_eq!(db.backlog_entry(e.id).await.unwrap().unwrap().state, "open");
        assert!(matches!(
            db.add_backlog_decision(9999, backlog_decision(), &ContextLabels::default())
                .await,
            Err(BacklogDecisionError::NotFound)
        ));
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_new_round_keeps_the_entry_and_what_each_option_does() {
        let (db, dir) = store("work-backlog-round").await;
        let p = project(&db, "Alpha").await;
        let e = proposed(&db, p, "Dark mode").await;
        let (first, _) = db
            .add_backlog_decision(e.id, backlog_decision(), &ContextLabels::default())
            .await
            .unwrap();
        let plain = |label: &str| NewOption {
            label: label.into(),
            ..Default::default()
        };
        let round = db
            .add_decision(
                p,
                NewDecision {
                    title: "Accept it, now with a date?".into(),
                    iterates: Some(first.id),
                    options: vec![plain("accept"), plain("Drop"), plain("Wait a month")],
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            (round.backlog_id, round.round, round.group_title.as_deref()),
            (Some(e.id), 2, Some("Ideas"))
        );
        let effects: Vec<&str> = round.options.iter().map(|o| o.effect.as_str()).collect();
        assert_eq!(effects, ["planned", "dropped", ""]);
        assert_eq!(
            db.backlog_entry(e.id)
                .await
                .unwrap()
                .unwrap()
                .open_decision_id,
            Some(round.id)
        );
        db.choose(round.id, round.options[0].id, "owner")
            .await
            .unwrap();
        let after = db.backlog_entry(e.id).await.unwrap().unwrap();
        assert_eq!(
            (after.state.as_str(), after.last_decision_id),
            ("planned", Some(round.id))
        );
        // Without a backlog decision, options do nothing to any entry.
        let other = db
            .add_decision(
                p,
                NewDecision {
                    title: "Unrelated".into(),
                    options: vec![plain("A"), plain("B")],
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(other.backlog_id, None);
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_backlog_context_reads_in_the_owners_words() {
        let e = BacklogEntry {
            audience: "owner".into(),
            department: "engineering".into(),
            id: 1,
            project_id: 1,
            kind: "bug".into(),
            title: "Slow board".into(),
            details: String::new(),
            state: "proposed".into(),
            trigger_note: String::new(),
            author: "head_review".into(),
            created_at: 0,
            updated_at: 0,
            open_decision_id: None,
            last_decision_id: None,
        };
        let labels = ContextLabels {
            kind: "Fallo conocido".into(),
            trigger: "Cuándo revisarlo".into(),
            comments: "Comentarios".into(),
            user: "Tú".into(),
            lead: "Trina".into(),
        };
        assert_eq!(
            backlog_context(&e, &[], &labels),
            "Slow board (Fallo conocido)"
        );
        let c = |author: &str, body: &str| BacklogComment {
            id: 1,
            backlog_id: 1,
            body: body.into(),
            author: author.into(),
            created_at: 0,
        };
        assert_eq!(
            backlog_context(
                &e,
                &[c("lead", "Seen twice"), c("user", " On Windows ")],
                &labels
            ),
            "Slow board (Fallo conocido)\n\nComentarios:\n- Trina, 1970-01-01: Seen twice\n- Tú, 1970-01-01: On Windows"
        );
    }

    #[tokio::test]
    async fn comments_on_backlog_entries_keep_their_state_and_order() {
        let (db, dir) = store("work-backlog-comments").await;
        let p = project(&db, "Alpha").await;
        let other = project(&db, "Beta").await;
        let new = |title: &str| NewBacklog {
            department: String::new(),
            kind: "idea".into(),
            title: title.into(),
            details: String::new(),
            trigger_note: String::new(),
        };
        let a = db.add_backlog(p, new("A"), "user", "open").await.unwrap();
        let b = db.add_backlog(p, new("B"), "lead", "open").await.unwrap();
        let c = db
            .add_backlog(other, new("C"), "user", "open")
            .await
            .unwrap();
        for (e, state) in [(&a, "done"), (&b, "dropped")] {
            db.update_backlog(
                e.id,
                BacklogPatch {
                    state: Some(state.into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }
        let before = db.backlog_entry(a.id).await.unwrap().unwrap();
        let first = db
            .add_backlog_comment(a.id, "  first  ", "user")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (first.body.as_str(), first.author.as_str()),
            ("first", "user")
        );
        db.add_backlog_comment(a.id, "second", "user")
            .await
            .unwrap()
            .unwrap();
        db.add_backlog_comment(b.id, "on b", "user")
            .await
            .unwrap()
            .unwrap();
        db.add_backlog_comment(c.id, "elsewhere", "user")
            .await
            .unwrap()
            .unwrap();
        assert!(
            db.add_backlog_comment(9999, "nowhere", "user")
                .await
                .unwrap()
                .is_none()
        );
        assert!(db.add_backlog_comment(a.id, "   ", "user").await.is_err());
        let after = db.backlog_entry(a.id).await.unwrap().unwrap();
        assert_eq!(after, before);
        assert_eq!(
            db.backlog_entry(b.id).await.unwrap().unwrap().state,
            "dropped"
        );
        let bodies = |l: Vec<BacklogComment>| l.into_iter().map(|c| c.body).collect::<Vec<_>>();
        assert_eq!(
            bodies(db.backlog_comments(a.id).await.unwrap()),
            ["first", "second"]
        );
        assert_eq!(
            bodies(db.project_backlog_comments(p).await.unwrap()),
            ["first", "second", "on b"]
        );
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_task_notice_is_never_posted_twice_in_a_row_even_after_a_restart() {
        let (db, dir) = store("work-notice-dedupe").await;
        let p = project(&db, "Alpha").await;
        let tasks: Vec<NewTask> = ["One", "Two"]
            .into_iter()
            .map(|t| NewTask {
                title: t.into(),
                objective: t.into(),
                ..Default::default()
            })
            .collect();
        db.file_tasks(p, "", &tasks, false).await.unwrap();
        let ids: Vec<i64> = db.tasks(p).await.unwrap().iter().map(|t| t.id).collect();
        let (one, two) = (ids[0], ids[1]);
        let post = |db: Sqlite, task: i64, body: &'static str, print: &'static str| async move {
            db.add_task_notice(p, task, body, print)
                .await
                .unwrap()
                .is_some()
        };

        assert!(post(db.clone(), one, "task_blocked|1|One", "A").await);
        assert!(
            !post(db.clone(), one, "task_blocked|1|One", "A").await,
            "the same notice right after is skipped"
        );
        // A message in the chat, or another task's notice, does not count as the task's last notice.
        db.add_message(p, "user", "text", "¿Qué pasa?")
            .await
            .unwrap();
        assert!(post(db.clone(), two, "task_blocked|1|One", "A").await);
        assert!(!post(db.clone(), one, "task_blocked|1|One", "A").await);
        // A, B, A: each one differs from the one before it.
        assert!(post(db.clone(), one, "task_blocked|1|One", "B").await);
        assert!(post(db.clone(), one, "task_blocked|1|One", "A").await);

        // A restart: a new connection to the same database still knows the last notice.
        db.pool.close().await;
        let db = Sqlite {
            pool: crate::db::open(&dir.join("murmuria.db")).await.unwrap(),
        };
        assert!(
            !post(db.clone(), one, "task_blocked|1|One", "A").await,
            "the same notice after a restart is skipped"
        );
        assert!(post(db.clone(), one, "task_done|1|One|task/1-one", "done").await);

        let notices: Vec<String> = db
            .messages(p)
            .await
            .unwrap()
            .into_iter()
            .filter(|m| m.kind == "notice")
            .map(|m| m.body)
            .collect();
        assert_eq!(
            notices,
            [
                "task_blocked|1|One",
                "task_blocked|1|One",
                "task_blocked|1|One",
                "task_blocked|1|One",
                "task_done|1|One|task/1-one"
            ]
        );
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_task_notice_said_once_stays_unsaid_after_other_notices_but_not_for_another_task() {
        let (db, dir) = store("work-notice-once").await;
        let p = project(&db, "Alpha").await;
        let tasks: Vec<NewTask> = ["One", "Two"]
            .into_iter()
            .map(|t| NewTask {
                title: t.into(),
                objective: t.into(),
                ..Default::default()
            })
            .collect();
        db.file_tasks(p, "", &tasks, false).await.unwrap();
        let ids: Vec<i64> = db.tasks(p).await.unwrap().iter().map(|t| t.id).collect();
        let (one, two) = (ids[0], ids[1]);
        let once = |db: Sqlite, task: i64, print: &'static str| async move {
            db.add_task_notice_once(p, task, "outage_move|1|local|a|b", print)
                .await
                .unwrap()
                .is_some()
        };

        assert!(once(db.clone(), one, "move\n10").await);
        db.add_task_notice(p, one, "task_blocked|1|One", "A")
            .await
            .unwrap();
        assert!(!once(db.clone(), one, "move\n10").await, "said before");
        assert!(once(db.clone(), two, "move\n10").await, "another task");
        assert!(once(db.clone(), one, "move\n20").await, "another limit");
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    fn run_in(project: i64) -> Run {
        Run {
            project_id: project,
            role: "starling".into(),
            cost_usd: 0.5,
            ok: true,
            started_at: 1,
            ..Run::default()
        }
    }

    #[tokio::test]
    async fn the_usage_version_moves_with_each_recorded_run_of_its_own_project() {
        let (db, dir) = store("work-usage-version").await;
        let (a, b) = (project(&db, "A").await, project(&db, "B").await);
        assert_eq!(db.usage_version(a).await.unwrap(), 0);
        assert_eq!(db.usage_version(b).await.unwrap(), 0);

        let first = db.add_run(run_in(a)).await.unwrap();
        assert!(first > 0);
        assert_eq!(db.usage_version(a).await.unwrap(), first);
        assert_eq!(
            db.usage_version(a).await.unwrap(),
            first,
            "reading again changes nothing"
        );
        assert_eq!(
            db.usage_version(b).await.unwrap(),
            0,
            "another project's run is not B's"
        );

        let second = db.add_run(run_in(a)).await.unwrap();
        assert!(second > first);
        assert_eq!(db.usage_version(a).await.unwrap(), second);

        let other = db.add_run(run_in(b)).await.unwrap();
        assert_eq!(db.usage_version(b).await.unwrap(), other);
        assert_eq!(db.usage_version(a).await.unwrap(), second);
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn runs_group_by_department_model_and_request_inside_the_range() {
        let (db, dir) = store("work-usage-cells").await;
        let p = project(&db, "A").await;
        let other = project(&db, "B").await;
        let request: i64 = sqlx::query_scalar(
            "INSERT INTO requests(project_id, number, title, owner_title, original, created_at)
             VALUES (?, 7, 'Request', 'Solicitud', 'Do it', 0) RETURNING id",
        )
        .bind(p)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        let piece: i64 = sqlx::query_scalar(
            "INSERT INTO tasks(project_id, title, department, request_id, state, created_at, updated_at, state_changed_at)
             VALUES (?, 'Piece', 'engineering', ?, 'done', 0, 0, 0) RETURNING id",
        )
        .bind(p)
        .bind(request)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        let order: i64 = sqlx::query_scalar(
            "INSERT INTO tasks(project_id, parent_id, title, department, request_id, state, created_at, updated_at,
                               state_changed_at)
             VALUES (?, ?, 'Order', 'engineering', ?, 'done', 0, 0, 0) RETURNING id",
        )
        .bind(p)
        .bind(piece)
        .bind(request)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO work_orders(task_id, piece_id, batch, position, specialty, starlings, formation, rounds,
                                     model, effort, location, created_at)
             VALUES (?, ?, 1, 1, 'implementation', 1, 'solo', 3, 'haiku', 'high', 'remote', 0)",
        )
        .bind(order)
        .bind(piece)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO order_members(task_id, slot, kind, model, first_model, created_at, updated_at)
             VALUES (?, 1, 'solo', 'sonnet', 'haiku', 0, 0)",
        )
        .bind(order)
        .execute(&db.pool)
        .await
        .unwrap();
        // A pair's order that is its own piece and has no department: it counts for engineering.
        let pair: i64 = sqlx::query_scalar(
            "INSERT INTO tasks(project_id, title, department, state, created_at, updated_at, state_changed_at)
             VALUES (?, 'Pair', '', 'done', 0, 0, 0) RETURNING id",
        )
        .bind(p)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO work_orders(task_id, piece_id, batch, position, specialty, starlings, formation, rounds,
                                     model, effort, location, created_at)
             VALUES (?, ?, 1, 2, 'implementation', 2, 'parallel', 3, 'opus', 'low', 'remote', 0)",
        )
        .bind(pair)
        .bind(pair)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO order_members(task_id, slot, kind, model, first_model, created_at, updated_at)
             VALUES (?, 1, 'part', 'opus', 'opus', 0, 0), (?, 2, 'part', 'sonnet', 'sonnet', 0, 0)",
        )
        .bind(pair)
        .bind(pair)
        .execute(&db.pool)
        .await
        .unwrap();
        let run =
            |task: Option<i64>, model: &str, at: i64, member: Option<i64>, escalated: &str| Run {
                project_id: p,
                task_id: task,
                provider: "claude".into(),
                model: model.into(),
                started_at: at,
                member,
                escalated_from: escalated.into(),
                ..run_in(p)
            };
        // The lone starling's run that was moved up and its run on the first model (a lone starling records no
        // seat), the head's review of the order, the second seat of the pair, the direction's call for the request
        // and the lead's chat; plus a run outside the range and another project's.
        for r in [
            run(Some(order), "sonnet", 10, None, "haiku"),
            run(Some(order), "haiku", 11, None, ""),
            Run {
                role: "head".into(),
                ..run(Some(order), "sonnet", 12, None, "")
            },
            run(Some(pair), "sonnet", 12, Some(2), ""),
            Run {
                request_id: Some(request),
                role: "direction".into(),
                ..run(None, "opus", 13, None, "")
            },
            run(None, "opus", 14, None, ""),
            run(Some(order), "sonnet", 20, None, ""),
            Run {
                project_id: other,
                ..run(None, "opus", 10, None, "")
            },
        ] {
            db.add_run(r).await.unwrap();
        }

        let cells = db.usage_cells(p, Some(10), Some(20)).await.unwrap();
        let rows = db.usage_rows(p, Some(10), Some(20)).await.unwrap();
        let total = |c: &[UsageCell]| c.iter().map(|c| c.totals.runs).sum::<i64>();
        assert_eq!(total(&cells), 6, "the range is [from, to) and one project");
        assert_eq!(
            total(&cells),
            rows.iter().map(|r| r.totals.runs).sum::<i64>(),
            "the same runs as the rows by role"
        );
        let find = |department: &str, model: &str, request: Option<i64>| {
            cells
                .iter()
                .find(|c| c.department == department && c.model == model && c.request_id == request)
        };
        let sonnet = find("engineering", "sonnet", Some(request)).unwrap();
        assert_eq!(
            sonnet.totals.runs, 2,
            "the task's request, by its seat or its own call"
        );
        assert_eq!(
            (sonnet.request_number, sonnet.request_title.as_deref()),
            (Some(7), Some("Solicitud"))
        );
        assert_eq!(
            find("engineering", "haiku", Some(request))
                .unwrap()
                .totals
                .runs,
            1
        );
        assert_eq!(
            find("", "opus", Some(request)).unwrap().totals.runs,
            1,
            "the direction's run has the request and no department"
        );
        assert_eq!(
            find("", "opus", None).unwrap().totals.runs,
            1,
            "the lead's chat"
        );
        assert_eq!(
            find("engineering", "sonnet", None).unwrap().totals.runs,
            1,
            "a piece without a department is engineering's"
        );

        let chosen = db.usage_chosen(p, Some(10), Some(20)).await.unwrap();
        assert_eq!(
            chosen.iter().map(|c| c.totals.runs).sum::<i64>(),
            3,
            "the starlings' runs, not the head's review"
        );
        let solo: Vec<_> = chosen.iter().filter(|c| c.task_id == order).collect();
        assert!(solo.iter().all(|c| {
            c.department == "engineering" && c.chosen_model == "haiku" && c.chosen_effort == "high"
        }));
        let moved = solo.iter().find(|c| c.model == "sonnet").unwrap();
        assert_eq!(
            (moved.totals.runs, moved.escalated, moved.rerouted),
            (1, 1, 0)
        );
        let kept = solo.iter().find(|c| c.model == "haiku").unwrap();
        assert_eq!((kept.totals.runs, kept.escalated, kept.rerouted), (1, 0, 0));
        let second = chosen.iter().find(|c| c.task_id == pair).unwrap();
        assert_eq!(
            (
                second.department.as_str(),
                second.chosen_model.as_str(),
                second.chosen_effort.as_str(),
                second.model.as_str()
            ),
            ("engineering", "sonnet", "low", "sonnet"),
            "the seat's own first model, the order's effort"
        );
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn the_usage_version_is_one_index_seek() {
        let (db, dir) = store("work-usage-version-plan").await;
        let plan: Vec<String> = sqlx::query(concat!("EXPLAIN QUERY PLAN ", usage_version_sql!()))
            .bind(1_i64)
            .fetch_all(&db.pool)
            .await
            .unwrap()
            .iter()
            .map(|r| sqlx::Row::get::<String, _>(r, "detail"))
            .collect();
        let plan = plan.join("\n");
        assert!(plan.contains("runs_project_latest"), "{plan}");
        assert!(!plan.contains("TEMP B-TREE"), "{plan}");
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
