//! Silbo's call on a temporary specialty: once its piece has ended, does it stay as a kept specialty of the
//! department or go? What Silbo is told, what it answers, and how the answer is read.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::CustomSpecialty;
use crate::claude::Reply;
use crate::envelope::{Envelope, Sealed};
use crate::work::Task;

pub const SILBO: &str = "You are Silbo, the coach of continuous improvement in Murmuria, a studio where a team of AI \
agents (starlings) builds what the owner asks. A department head made a specialty to measure for one piece of work, \
and the piece has ended. Decide whether the specialty stays for the department's next pieces (keep true) or goes (keep \
false). Keep it when the work orders that used it went well and the know-how or role it gives will come up again in \
this project; let it go when it was only for this piece, when it did not help, or when the department already has a \
specialty that does the same (then name that one in the reason). Give the reason in one or two sentences, in the \
language of the piece, with no secrets, personal paths or private data.";

/// One work order that used the specialty and how it went.
#[derive(Debug, Clone, Default)]
pub struct OrderUse {
    pub id: i64,
    pub title: String,
    pub state: String,
    pub outcome: String,
    /// Every finding of the order: (round, severity, text, state).
    pub findings: Vec<(i64, String, String, String)>,
}

/// What Silbo needs to decide on one specialty.
#[derive(Debug, Clone)]
pub struct SpecialtyInput {
    pub project_name: String,
    /// The department's name.
    pub department: String,
    pub specialty: CustomSpecialty,
    /// The songs the specialty carries: (reference, name).
    pub songs: Vec<(String, String)>,
    /// The piece it was made for.
    pub piece: Task,
    pub orders: Vec<OrderUse>,
    /// The department's permanent and kept specialties as `name (kind): description`, to spot a duplicate.
    pub peers: Vec<String>,
    pub cwd: PathBuf,
    pub model: String,
    /// low, medium, high, xhigh or max; empty leaves it to the CLI.
    pub effort: String,
}

#[derive(Debug, Clone, Default)]
pub struct SpecialtyOut {
    pub keep: bool,
    pub reason: String,
    pub reply: Reply,
}

pub fn schema() -> Value {
    json!({"type": "object", "additionalProperties": false, "required": ["keep", "reason"],
        "properties": {"keep": {"type": "boolean"}, "reason": {"type": "string"}}})
}

/// The answer as the call returned it; one without a reason is no answer.
pub fn parse(reply: Reply) -> Option<SpecialtyOut> {
    let keep = reply.structured["keep"].as_bool()?;
    let reason = reply.structured["reason"].as_str()?.trim().to_owned();
    (!reason.is_empty()).then_some(SpecialtyOut {
        keep,
        reason,
        reply,
    })
}

pub fn prompt(i: &SpecialtyInput) -> Sealed {
    let s = &i.specialty;
    Envelope::new(SILBO)
        .say("`piece` is the piece of work the specialty was made for, and `piece_summary` what its head planned.")
        .say("`specialty` is the one to decide on: its name, its kind (a starling someone is assigned to, or a song of know-how a starling carries) and what it does.")
        .say("Each `song` is one a song-kind specialty carries, as its reference and name.")
        .say("Each `work_order` is one that used the specialty, with how it ended; each `finding` is one review finding on those orders: the order, its round, its severity and what happened to it, then its text.")
        .say("Each `peer` is a specialty the department already has (a house one or a kept one): a duplicate of one of them is not worth keeping.")
        .data("project", i.project_name.as_str())
        .data("department", i.department.as_str())
        .data("piece", format!("#{}: {}", i.piece.id, i.piece.title))
        .data("piece_summary", i.piece.plan.as_str())
        .data(
            "specialty",
            format!("{} ({}): {}", s.name, s.kind.as_str(), s.description),
        )
        .items(
            "song",
            i.songs
                .iter()
                .map(|(reference, name)| format!("{reference}: {name}")),
        )
        .items(
            "work_order",
            i.orders.iter().map(|o| {
                format!(
                    "#{}: {} ({}{})",
                    o.id,
                    o.title,
                    o.state,
                    if o.outcome.is_empty() {
                        String::new()
                    } else {
                        format!(", {}", o.outcome)
                    }
                )
            }),
        )
        .items(
            "finding",
            i.orders.iter().flat_map(|o| {
                o.findings.iter().map(move |(round, severity, text, state)| {
                    format!("order #{}, round {round}, {severity}, {state}: {text}", o.id)
                })
            }),
        )
        .items("peer", i.peers.iter().map(String::as_str))
        .seal()
}

/// What asking Silbo came to.
#[derive(Debug)]
pub enum Asked {
    /// Silbo answered.
    Answer(Box<SpecialtyOut>),
    /// No call was made (a cap, an outage, a model not ready): nothing failed, a later pass tries again.
    NoCall,
    /// The call was made and failed: wait a while before asking again.
    Failed,
}
