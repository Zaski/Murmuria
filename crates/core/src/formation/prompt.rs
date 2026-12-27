//! What the agents of a formation read and answer, beyond a starling's own work: a chorus member examining another
//! one's attempt, a debate side's turn, the head ruling a debate, and the head ruling on an order at its round cap.
//! Each is an envelope, a schema and the answer as the code reads it.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::brakes::ReviewFinding;
use crate::claude::Reply;
use crate::detect;
use crate::envelope::{Envelope, Sealed};
use crate::orders::WorkOrderView;
use crate::work::Task;

/// A trimmed string field of a structured answer.
fn field(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().trim().to_owned()
}

// ------------------------------------------------------------------------------------------------- chorus

/// What a chorus member reads to examine another member's attempt at the same order.
#[derive(Debug, Clone, Default)]
pub struct ExamineInput {
    pub task: Task,
    pub order: WorkOrderView,
    /// What the order is judged against.
    pub bar: String,
    pub rules: Vec<String>,
    pub settled: Vec<String>,
    /// The examiner's seat.
    pub examiner: i64,
    /// The seat whose attempt it examines.
    pub candidate: i64,
    /// How many candidates the chorus has.
    pub of: i64,
    /// What the candidate says it did, and the checks it ran.
    pub summary: String,
    pub checks: String,
    /// A change order's attempt, clipped.
    pub diff: String,
    /// A report order's attempt.
    pub delivery: String,
    /// The candidate's worktree (a change order) or the piece's (a report).
    pub cwd: PathBuf,
    /// The examiner's process key.
    pub key: i64,
    pub model: String,
    pub effort: String,
    pub retry: Option<detect::Retry>,
}

impl ExamineInput {
    pub fn report(&self) -> bool {
        self.order.delivers == "report"
    }
}

/// What the examiner found.
#[derive(Debug, Clone, Default)]
pub struct ExamineOut {
    pub faults: Vec<ReviewFinding>,
    pub summary: String,
    pub reply: Reply,
}

pub const EXAMINER: &str = "You are an examiner in Murmuria, a studio where a team of AI agents (starlings) builds \
what the user asks. Several starlings did the same work order on their own, and the best attempt is kept. You examine \
one other starling's attempt, `candidate`: find what is wrong with it against the order's bar, what was agreed when \
the order was written, and the owner's rules. You cannot change files. Judge the attempt on its own: never compare it \
with another attempt, and never mention one.
- List faults, each concrete, marked blocking, major or minor. An empty list is right when nothing is wrong.
- basis: bar (the bar is not met), rule (an owner's rule is broken), defect (a bug, a regression, a secret, personal \
data) or new (something the bar does not ask for). Something new is minor at most, however you mark it.
- A blocking or major fault needs proof: location (where is `path:line`, evidence the text there), command (where is \
the command you ran, evidence the output that shows the problem; only when you can run commands) or quote (evidence \
a passage of at least a few words, where the file it is in, change or delivery). A serious fault without proof that \
holds counts as minor, and only proven serious faults count against the attempt. Minor faults use proof kind none.
- summary: your verdict on the attempt in one or two sentences, in English.";

pub const EXAMINER_BLOCKS: &[&str] = &[
    "task",
    "objective",
    "bar",
    "candidate",
    "builder_summary",
    "builder_checks",
    "change",
    "delivery",
    "settled",
    "owner_rule",
    "retry_reason",
];

pub fn examine_message(i: &ExamineInput) -> Sealed {
    let e = Envelope::new(EXAMINER)
        .say(
            "The work order is in `task` (its number and title), `objective` and `bar`, what it must meet as agreed \
             when it was written.",
        )
        .say("`candidate` says which attempt you examine.")
        .say("`builder_summary` is what its starling says it did and `builder_checks` the checks it ran.")
        .say(if i.report() {
            "`delivery` is the attempt: a report. You read the project's files; you cannot run commands."
        } else {
            "`change` is the attempt, and the current folder holds it: read its files, and you may run the \
             project's checks."
        })
        .say_if(
            !i.settled.is_empty(),
            "Each `settled` is decided or fixed already: never raise it again; a fault that repeats one is dropped.",
        )
        .data("task", format!("#{}: {}", i.task.id, i.task.title))
        .data("objective", i.task.objective.as_str())
        .data("bar", i.bar.as_str())
        .data(
            "candidate",
            format!("attempt {} of {}", i.candidate, i.of.max(i.candidate)),
        )
        .data("builder_summary", i.summary.as_str())
        .data_opt("builder_checks", i.checks.as_str())
        .data_opt("change", if i.report() { "" } else { i.diff.as_str() })
        .data_opt(
            "delivery",
            if i.report() { i.delivery.as_str() } else { "" },
        )
        .items("settled", i.settled.iter().map(String::as_str));
    let e = crate::orders::prompt::keep_to(e, &i.rules, &[]);
    crate::pipeline::with_retry(e, &i.retry).seal()
}

/// The examiner's answer: faults shaped as a review's findings.
pub fn examine_schema() -> Value {
    json!({"type": "object", "additionalProperties": false, "required": ["faults", "summary"],
        "properties": {"faults": {"type": "array", "items": crate::pipeline::finding_schema()},
            "summary": {"type": "string"}}})
}

pub fn parse_examine(reply: Reply) -> ExamineOut {
    ExamineOut {
        faults: crate::pipeline::findings_of(&reply.structured["faults"]),
        summary: field(&reply.structured, "summary"),
        reply,
    }
}

// ------------------------------------------------------------------------------------------------- debate

/// A debate side's turn: its blind proposal, or its one rebuttal of the other side's.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Turn {
    #[default]
    Proposal,
    Rebuttal {
        own: String,
        other: String,
    },
}

/// What one side of a debate reads for one turn.
#[derive(Debug, Clone, Default)]
pub struct DebateInput {
    pub task: Task,
    pub order: WorkOrderView,
    /// The order's text.
    pub what: String,
    pub bar: String,
    /// What the earlier orders it waits for gave: (code, title, text).
    pub inputs: Vec<(String, String, String)>,
    /// The order's songs, read at its layer.
    pub songs: Vec<crate::songs::Resolved>,
    pub rules: Vec<String>,
    pub lessons: Vec<String>,
    pub preferences: String,
    /// The approach this side argues for.
    pub position: String,
    /// 1 or 2.
    pub side: i64,
    pub turn: Turn,
    pub cwd: PathBuf,
    pub key: i64,
    pub model: String,
    pub effort: String,
    pub retry: Option<detect::Retry>,
}

#[derive(Debug, Clone, Default)]
pub struct DebateOut {
    /// The proposal or the rebuttal.
    pub argument: String,
    pub summary: String,
    pub reply: Reply,
}

pub const DEBATER: &str = "You are a starling in Murmuria, a studio where a team of AI agents builds what the user \
asks. A work order asks for a choice between two approaches, and two starlings argue them before the head of the \
department rules. You argue for `position`, the approach you were given, as well as it can honestly be argued. You \
read the project's files (you cannot change anything or run commands); ground every claim in what you find, and name \
real files.
- argument: your proposal or your rebuttal, as the turn below says, in English.
- summary: what you argued, in one sentence.
Never put secrets, personal paths or private data in your answer.";

pub const DEBATER_BLOCKS: &[&str] = &[
    "work_order",
    "do",
    "bar",
    "file",
    "song",
    "input",
    "position",
    "own_proposal",
    "other_proposal",
    "owner_rule",
    "lesson",
    "preferences",
    "retry_reason",
];

pub fn debate_message(i: &DebateInput) -> Sealed {
    let o = &i.order;
    let e = Envelope::new(DEBATER)
        .say("`work_order` names the order, `do` is what it asks and `bar` what it must meet.")
        .say("Each `file`, when present, is a project path the order is about.")
        .say(crate::orders::prompt::SAY_SONGS)
        .say("Each `input`, when present, is what an earlier order of the same piece delivered.")
        .say("`preferences`, when present, holds the owner's tool preferences.");
    let e = match &i.turn {
        Turn::Proposal => e.say(
            "This is your first turn: write your proposal, how the order would be done your way, what it gives, \
             what it costs and its risks, concrete enough to build from. You do not see the other side's proposal, \
             and it does not see yours.",
        ),
        Turn::Rebuttal { .. } => e.say(
            "This is your second and last turn: `own_proposal` is your proposal and `other_proposal` the other \
             side's. Write one rebuttal: where the other proposal falls short against `bar`, what in yours answers \
             it, and what of theirs you would take. There is no third turn.",
        ),
    };
    let e = e
        .data("work_order", format!("{}: {}", o.code, i.task.title.trim()))
        .data("do", i.what.as_str())
        .data("bar", i.bar.as_str())
        .items("file", o.files.iter().map(String::as_str));
    let e = crate::orders::prompt::sing(e, &i.songs)
        .items(
            "input",
            i.inputs
                .iter()
                .map(|(code, title, text)| format!("{code} {title}:\n{text}")),
        )
        .data("position", i.position.as_str());
    let e = match &i.turn {
        Turn::Proposal => e,
        Turn::Rebuttal { own, other } => e
            .data("own_proposal", own.as_str())
            .data("other_proposal", other.as_str()),
    };
    let e = e.data_opt("preferences", i.preferences.as_str());
    let e = crate::orders::prompt::keep_to(e, &i.rules, &i.lessons);
    crate::pipeline::with_retry(e, &i.retry).seal()
}

pub fn debate_schema() -> Value {
    json!({"type": "object", "additionalProperties": false, "required": ["argument", "summary"],
        "properties": {"argument": {"type": "string"}, "summary": {"type": "string"}}})
}

pub fn parse_debate(reply: Reply) -> DebateOut {
    let s = &reply.structured;
    DebateOut {
        argument: if s.is_null() {
            reply.result.trim().to_owned()
        } else {
            field(s, "argument")
        },
        summary: field(s, "summary"),
        reply,
    }
}

/// What the head reads to rule a debate: both positions, both proposals and both rebuttals.
#[derive(Debug, Clone, Default)]
pub struct ArbitrateInput {
    pub task: Task,
    pub order: WorkOrderView,
    pub what: String,
    pub bar: String,
    pub rules: Vec<String>,
    pub lessons: Vec<String>,
    pub settled: Vec<String>,
    pub positions: [String; 2],
    pub proposals: [String; 2],
    pub rebuttals: [String; 2],
    pub owner_language: String,
    /// The head's name.
    pub head: String,
    /// Manual mode: the owner decides, the head recommends.
    pub manual: bool,
    pub cwd: PathBuf,
    pub model: String,
    pub effort: String,
    pub retry: Option<detect::Retry>,
}

/// The head's ruling on a debate, with the record the owner reads.
#[derive(Debug, Clone, Default)]
pub struct ArbitrateOut {
    /// What is to be done, for the starling that builds it.
    pub ruling: String,
    /// The strongest point of the side ruled against.
    pub dissent: String,
    /// The side whose approach the ruling follows: 1 or 2, or 0 for a mix of both.
    pub sided_with: i64,
    /// One sentence for the team.
    pub summary: String,
    pub title: String,
    /// What was at stake, in one plain sentence for the owner.
    pub question: String,
    pub context: String,
    pub recommendation: String,
    pub why: String,
    pub improves: String,
    pub build: OptionText,
    pub drop: OptionText,
    pub reply: Reply,
}

pub const ARBITER: &str = "You are the head of a department in Murmuria, a studio where a team of AI agents \
(starlings) builds what the user asks. You wrote one of your work orders as a debate: two starlings argued the two \
positions, each with a proposal and one rebuttal. Now you rule, and your ruling is what gets built. Judge against \
`bar`, what was agreed when the order was written, and the owner's rules; weigh the arguments, not who argued them.
- ruling: what is to be done, in English, concrete enough for a starling to build from without reading the debate: \
the approach chosen (one side's, or a mix of both) and the points of the other side it keeps.
- dissent: the strongest point of the side you ruled against, and what is lost by not taking it, in English.
- sided_with: 1 or 2 for the side whose approach the ruling follows, 0 for a mix of both.
- summary: your ruling in one English sentence for the team.
Then write the record of the ruling the owner reads, in `owner_language`, the way a client director of a studio would \
put a choice to the client who hired it: title (under ten words), question (one plain sentence on what was at stake), \
context (who asks, which is you, named in `head`; why the choice mattered; what each approach improves in the \
product), recommendation (why your ruling, in one sentence), why, improves, and the two options build (build what you \
ruled) and drop (drop the order), each with a label of a few words, a one-line summary and honest pros and cons as \
short phrases separated by «; ». No jargon, no file names, and never list spending more usage or tokens as a con.";

pub const ARBITER_BLOCKS: &[&str] = &[
    "work_order",
    "do",
    "bar",
    "head",
    "position",
    "proposal",
    "rebuttal",
    "settled",
    "owner_language",
    "owner_rule",
    "lesson",
    "retry_reason",
];

/// «Side 1: text».
fn sides(texts: &[String; 2]) -> impl Iterator<Item = String> + '_ {
    texts
        .iter()
        .enumerate()
        .map(|(k, t)| format!("Side {}: {t}", k + 1))
}

pub fn arbitrate_message(i: &ArbitrateInput) -> Sealed {
    let o = &i.order;
    let e = Envelope::new(ARBITER)
        .say(
            "`work_order` names the order and `do` is what it asked; `bar` is what it is judged against. `head` is \
             your name.",
        )
        .say(
            "Each `position` is one side's approach, each `proposal` its first turn (written without seeing the \
             other's) and each `rebuttal` its answer to the other side's proposal, all in side order.",
        )
        .say("Each `settled` is decided or fixed already: do not reopen it.")
        .say("`owner_language` is the owner's language: write the record in it.")
        .say(if i.manual {
            "Working mode: manual. The owner decides; your ruling is your recommendation."
        } else {
            "Working mode: autopilot. Your ruling is built at once; the owner sees it."
        })
        .data("work_order", format!("{}: {}", o.code, i.task.title.trim()))
        .data("do", i.what.as_str())
        .data("bar", i.bar.as_str())
        .data("head", i.head.as_str())
        .items("position", sides(&i.positions))
        .items("proposal", sides(&i.proposals))
        .items("rebuttal", sides(&i.rebuttals))
        .items("settled", i.settled.iter().map(String::as_str))
        .data("owner_language", i.owner_language.as_str());
    let e = crate::orders::prompt::keep_to(e, &i.rules, &i.lessons);
    crate::pipeline::with_retry(e, &i.retry).seal()
}

fn option_schema() -> Value {
    let text = json!({"type": "string"});
    json!({"type": "object", "additionalProperties": false,
        "required": ["label", "summary", "pros", "cons"],
        "properties": {"label": text, "summary": text, "pros": text, "cons": text}})
}

fn option_of(v: &Value) -> OptionText {
    OptionText {
        label: field(v, "label"),
        summary: field(v, "summary"),
        pros: field(v, "pros"),
        cons: field(v, "cons"),
    }
}

pub fn arbitrate_schema() -> Value {
    let text = json!({"type": "string"});
    json!({"type": "object", "additionalProperties": false,
        "required": ["ruling", "dissent", "sided_with", "summary", "title", "question", "context", "recommendation",
            "why", "improves", "build", "drop"],
        "properties": {"ruling": text, "dissent": text,
            "sided_with": {"type": "integer", "minimum": 0, "maximum": 2},
            "summary": text, "title": text, "question": text, "context": text, "recommendation": text, "why": text,
            "improves": text, "build": option_schema(), "drop": option_schema()}})
}

/// The head's ruling as the schema gives it; a side outside 0 to 2 counts as a mix.
pub fn parse_arbitrate(reply: Reply) -> ArbitrateOut {
    let s = &reply.structured;
    let sided_with = s["sided_with"].as_i64().filter(|n| (0..=2).contains(n));
    ArbitrateOut {
        ruling: field(s, "ruling"),
        dissent: field(s, "dissent"),
        sided_with: sided_with.unwrap_or(0),
        summary: field(s, "summary"),
        title: field(s, "title"),
        question: field(s, "question"),
        context: field(s, "context"),
        recommendation: field(s, "recommendation"),
        why: field(s, "why"),
        improves: field(s, "improves"),
        build: option_of(&s["build"]),
        drop: option_of(&s["drop"]),
        reply,
    }
}

// ------------------------------------------------------------------------------------------------- the round cap

/// The head's verdict on an order at its round cap: commit the change as it is, or drop the order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Verdict {
    Accept,
    #[default]
    Drop,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Drop => "drop",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "accept" => Some(Self::Accept),
            "drop" => Some(Self::Drop),
            _ => None,
        }
    }

    /// The effect of the decision option that stands for it.
    pub fn effect(self) -> &'static str {
        match self {
            Self::Accept => "accept_order",
            Self::Drop => "drop_order",
        }
    }

    pub fn of_effect(effect: &str) -> Option<Self> {
        match effect {
            "accept_order" => Some(Self::Accept),
            "drop_order" => Some(Self::Drop),
            _ => None,
        }
    }
}

/// One option of the ruling as the head words it for the owner.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OptionText {
    pub label: String,
    pub summary: String,
    pub pros: String,
    pub cons: String,
}

/// What the head reads to rule on an order at its cap.
#[derive(Debug, Clone, Default)]
pub struct RuleInput {
    pub task: Task,
    pub order: WorkOrderView,
    /// The order's text.
    pub what: String,
    /// What the order is judged against.
    pub bar: String,
    pub rules: Vec<String>,
    pub lessons: Vec<String>,
    pub settled: Vec<String>,
    /// Why the order is at its cap.
    pub why: String,
    /// The open serious findings, each with its proof.
    pub findings: Vec<String>,
    /// What the starling says it did.
    pub summary: String,
    /// The change in short (its files and sizes), clipped.
    pub change: String,
    /// A possible secret is still in the change: only dropping is possible.
    pub secret: bool,
    /// Manual mode: the owner decides, the head recommends.
    pub manual: bool,
    pub owner_language: String,
    /// The head's name.
    pub head: String,
    pub cwd: PathBuf,
    pub model: String,
    pub effort: String,
    pub retry: Option<detect::Retry>,
}

/// The head's ruling.
#[derive(Debug, Clone, Default)]
pub struct RuleOut {
    pub verdict: Verdict,
    /// Why, in one English sentence for the team.
    pub reason: String,
    pub title: String,
    pub summary: String,
    pub context: String,
    pub recommendation: String,
    pub why: String,
    pub improves: String,
    pub accept: OptionText,
    pub drop: OptionText,
    pub reply: Reply,
}

pub const HEAD_RULING: &str = "You are the head of a department in Murmuria, a studio where a team of AI agents \
(starlings) builds what the user asks. One of your work orders reached its round cap: the reviews still found serious \
problems when no round of fixes was left. You rule on it, and nobody does more work on it.
- accept: the change is committed as it is, and every open finding goes to the backlog as a bug to fix later. Choose \
it when the change does what the order asks and the findings are fixable afterwards.
- drop: the order ends cancelled and its change is discarded (Murmuria keeps a copy); you then plan its work again, \
in smaller orders or another way, so nothing that was agreed is lost. Choose it when the change does not do what the \
order asks, or would harm the project once committed.
Judge against `bar`, what was agreed when the order was written, and the owner's rules; never against something new.
reason: why you chose it, in one English sentence for the team.
Then write the decision the owner reads, in `owner_language`, the way a client director of a studio would put a \
choice to the client who hired it: title (under ten words), summary (one plain sentence on what is at stake), \
context (who asks, which is you, named in `head`; why it is asked; what each choice improves in the product), \
recommendation (why your verdict, in one sentence), why, improves, and the two options accept and drop, each with a \
label of a few words, a one-line summary and honest pros and cons as short phrases separated by «; ». No jargon, no \
file names, and never list spending more usage or tokens as a con.";

pub const RULING_BLOCKS: &[&str] = &[
    "work_order",
    "do",
    "bar",
    "head",
    "cap_reason",
    "finding",
    "starling_summary",
    "change",
    "settled",
    "owner_language",
    "owner_rule",
    "lesson",
    "retry_reason",
];

pub fn rule_message(i: &RuleInput) -> Sealed {
    let o = &i.order;
    let e = Envelope::new(HEAD_RULING)
        .say(
            "`work_order` names the order and `do` is what it asked; `bar` is what it is judged against. `head` is \
             your name.",
        )
        .say("`cap_reason` is why the order is at its cap; each `finding` is an open serious finding with its proof.")
        .say("`starling_summary` is what the starling says it did, and `change` the change in short.")
        .say("Each `settled` is decided or fixed already: do not reopen it.")
        .say("`owner_language` is the owner's language: write the decision in it.")
        .say(if i.manual {
            "Working mode: manual. The owner decides; your verdict is your recommendation."
        } else {
            "Working mode: autopilot. Your verdict is applied at once; the owner sees it and may revise it."
        })
        .say_if(
            i.secret,
            "Vigía still finds a possible secret in the change: it cannot be committed, so the verdict is drop.",
        )
        .data("work_order", format!("{}: {}", o.code, i.task.title.trim()))
        .data("do", i.what.as_str())
        .data("bar", i.bar.as_str())
        .data("head", i.head.as_str())
        .data("cap_reason", i.why.as_str())
        .items("finding", i.findings.iter().map(String::as_str))
        .data_opt("starling_summary", i.summary.as_str())
        .data_opt("change", i.change.as_str())
        .items("settled", i.settled.iter().map(String::as_str))
        .data("owner_language", i.owner_language.as_str());
    let e = crate::orders::prompt::keep_to(e, &i.rules, &i.lessons);
    crate::pipeline::with_retry(e, &i.retry).seal()
}

pub fn rule_schema() -> Value {
    let text = json!({"type": "string"});
    let option = option_schema();
    json!({"type": "object", "additionalProperties": false,
        "required": ["verdict", "reason", "title", "summary", "context", "recommendation", "why", "improves",
            "accept", "drop"],
        "properties": {"verdict": {"type": "string", "enum": ["accept", "drop"]}, "reason": text, "title": text,
            "summary": text, "context": text, "recommendation": text, "why": text, "improves": text,
            "accept": option, "drop": option}})
}

/// The head's answer as the schema gives it; None when it carries no verdict.
pub fn parse_rule(reply: Reply) -> Option<RuleOut> {
    let s = &reply.structured;
    let verdict = Verdict::parse(s["verdict"].as_str().unwrap_or_default())?;
    Some(RuleOut {
        verdict,
        reason: field(s, "reason"),
        title: field(s, "title"),
        summary: field(s, "summary"),
        context: field(s, "context"),
        recommendation: field(s, "recommendation"),
        why: field(s, "why"),
        improves: field(s, "improves"),
        accept: option_of(&s["accept"]),
        drop: option_of(&s["drop"]),
        reply,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::open;

    #[test]
    fn the_ruling_message_uses_only_its_blocks_and_says_the_mode() {
        let i = RuleInput {
            task: Task {
                title: "Tip calculator".into(),
                ..Default::default()
            },
            bar: "Prints the tip".into(),
            why: "Not approved at round 3 of 3".into(),
            findings: vec!["[major] wrong rounding (proof: tip.cr:1)".into()],
            owner_language: "es".into(),
            head: "Bit".into(),
            secret: true,
            ..Default::default()
        };
        let p = open(rule_message(&i).text()).unwrap();
        for (label, _) in &p.blocks {
            assert!(RULING_BLOCKS.contains(&label.as_str()), "{label}");
        }
        assert_eq!(p.block("bar"), Some("Prints the tip"));
        assert_eq!(p.block("head"), Some("Bit"));
        assert!(p.instructions.contains("autopilot") && p.instructions.contains("verdict is drop"));
        let manual = RuleInput {
            manual: true,
            secret: false,
            ..i
        };
        let p = open(rule_message(&manual).text()).unwrap();
        assert!(p.instructions.contains("manual") && !p.instructions.contains("verdict is drop"));
    }

    #[test]
    fn a_ruling_without_a_verdict_is_unusable() {
        assert!(parse_rule(Reply::default()).is_none());
        let reply = Reply {
            structured: json!({"verdict": "accept", "reason": "fine", "accept": {"label": "Aceptar"}}),
            ..Default::default()
        };
        let out = parse_rule(reply).unwrap();
        assert_eq!(
            (out.verdict, out.accept.label.as_str()),
            (Verdict::Accept, "Aceptar")
        );
        for v in [Verdict::Accept, Verdict::Drop] {
            assert_eq!(Verdict::parse(v.as_str()), Some(v));
            assert_eq!(Verdict::of_effect(v.effect()), Some(v));
        }
    }
}
