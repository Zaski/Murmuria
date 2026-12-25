//! What a head and a starling read, as envelopes ([`crate::envelope`]): fixed instructions above the seal and every
//! variable text in a named block below it. A head reads its assignment, its board and its own department's lessons;
//! a starling reads only its work order and what the order carries.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::fit::{
    DELIVERS, MAX_FILES, MAX_ORDERS, MAX_SETTLED, MAX_SONGS, RUNNABLE_FORMATIONS, SIZES,
};
use super::store::{HeadBoard, WorkOrderView};
use crate::detect;
use crate::envelope::{Envelope, Sealed};
use crate::pipeline::{MAX_ROUNDS, SAY_KEEP, SAY_NOT_GIT, SAY_RESUMED_FILES, SAY_RESUMED_GIT};
use crate::work::Task;

pub const HEAD_ORDERS: &str = "You are the head of a department in Murmuria, a studio where a team of AI agents \
(starlings) builds what the user asks; `you_are` says which. You organise your department's part of the user's \
request; you never do the work yourself. You read the project's files (you cannot change anything or run commands), \
then split your assignment into small work orders, each with one owner, and answer with:
- summary: your plan for the piece in a few sentences, for the project's direction and the user.
- orders: one per piece of work, in the order they run. For each, pick the specialty, how many starlings, the model, \
the effort, the songs, local or remote, and whether it needs an unrestricted model. Start from `starling_default`, \
which builds well from a clear order; go above it only when the order itself is hard or risky, and say so in why. An \
order that follows a design already written rarely is. Local models are slow, so give them small, well-cut orders. \
Every turn of a starling reads again all its session has seen, so one long session costs far more than several short \
ones: cut each order to one behaviour or contract in a few files, that one short session finishes and leaves the \
project working. size is large only when the order cannot be divided. what: what to do, concrete enough to \
follow without guessing. done_when: how anyone can check it is finished. files: only paths inside the project. why: \
only when it changes how the work is done or explains a choice above `starling_default`, else empty. A starling reads only its own order, never the user's words \
or your assignment, so put in the order everything it needs. delivers: report when the delivery is a text that other \
orders or heads build on (a plan, a design, a brief), and change when it edits the project. after: the positions (1 \
is the first) of earlier orders whose delivery this one needs. title: in the language in `owner_language`; \
everything else in English.
- settled: the choices you made yourself, one line each with what you chose and why.
- needs_user and question: a choice only the user can make, the way the rules for asking below say; otherwise empty.
The working mode is in the prompt. Autopilot: settle yourself what a department head can settle (reversible, small, \
or clearly following the user's direction) and list it in settled; ask only what is truly the user's: product \
direction, money or usage, anything hard to undo. Manual: every choice is the user's, so settled stays empty and \
each choice goes into needs_user. Never put secrets, personal paths or private data in your answer.";

pub const STARLING: &str = "You are a starling in Murmuria, a studio where a team of AI agents builds what the user \
asks. You get one work order from the head of your department. Do it completely in the current folder, then check it \
the way done_when says (build, tests, running the script...).
- Stay inside the current folder. Do not commit, push, merge, switch branches or change Git settings: Murmuria \
commits your work after a review.
- Follow the tool preferences you are given; when the first choice is not available, use the next one.
- needs_user is only for when you could not finish without the user (a choice only they can make, something only \
they can provide, a tool you may not install), and then question is filled too, the way the rules for asking below \
say. If you finished, leave it empty: optional ideas, follow-ups and notes such as «rewrite in Crystal once it is \
installed» go to backlog, never into files of the project.
- Folders copied from the project that are Git repositories of their own (private notes, for example) are \
writable: change them when the order asks it, and your change is reviewed with the order and then applied to the \
real folder. Other copied paths are read-only.
- A chore that needs no choice but that you may not do (delete a leftover outside the current folder, run a command \
you are not allowed to) is never a question: finish the order and list the chore at the end of summary under «For \
the owner», ready to paste or run.
- Never write secrets, tokens, personal paths or private data into files.
- If you are given findings from a review, fix every one of them.
- Rust builds go to the shared folder in CARGO_TARGET_DIR: leave that variable as it is and never build into a \
`target` folder of the project.
- summary: what you did, in the language of the order's title. checks: what you ran to verify it and the result. commit_message: one short \
English line in the imperative mood, then optionally a blank line and a short body; no attribution lines.";

pub const REPORTING_STARLING: &str = "You are a starling in Murmuria, a studio where a team of AI agents builds what \
the user asks. You get one work order from the head of your department, and its delivery is a report: a text that \
other starlings and heads build on (a plan, a design, a brief, an analysis). You read the project's files; you cannot \
change anything or run commands. Answer with:
- delivery: the report itself, ready to build on, in English. Name real files and commands. Every order that waits \
for it carries it whole through all its work, so keep it under 12,000 characters: what was decided, the names and \
signatures others must share, and which file holds what. Leave out the code a builder will write, what the files \
already say and the options you dropped.
- summary: what the report says, in one or two sentences.
- needs_user and question: only when it cannot be written without a choice only the user can make, the way the rules \
for asking below say; otherwise empty.
- backlog: optional ideas and follow-ups for the project.
Never put secrets, personal paths or private data in your answer.";

/// Everything a head reads for one piece.
#[derive(Debug, Clone, Default)]
pub struct HeadInput {
    pub piece: Task,
    /// One line about its own department.
    pub you_are: String,
    pub owner_language: String,
    pub board: HeadBoard,
    pub lessons: Vec<String>,
    pub rules: Vec<String>,
    pub preferences: String,
    /// One line each: `key: name`.
    pub specialties: Vec<String>,
    /// One line each: `ref: name`.
    pub songs: Vec<String>,
    /// One line each about a model it may choose.
    pub models: Vec<String>,
    /// The owner's default model and effort for starlings, where the head's choice starts.
    pub starling_default: String,
    /// The schema's lists.
    pub specialty_keys: Vec<String>,
    pub song_refs: Vec<String>,
    pub model_refs: Vec<String>,
    pub manual: bool,
    pub may_choose: bool,
    /// What the owner said of an earlier delivery of the piece.
    pub findings: Vec<String>,
    /// Why its last orders could not be used, on a corrective call.
    pub unusable: Vec<String>,
    pub retry: Option<detect::Retry>,
    pub cwd: PathBuf,
    pub model: String,
    pub effort: String,
}

/// Everything a starling reads: its work order and what the order carries.
#[derive(Debug, Clone, Default)]
pub struct StarlingInput {
    pub task_id: i64,
    pub project_id: i64,
    pub order: WorkOrderView,
    pub title: String,
    pub what: String,
    pub done_when: String,
    /// The names of the songs on the order.
    pub songs: Vec<String>,
    /// What the earlier orders it waits for gave: (code, title, text).
    pub inputs: Vec<(String, String, String)>,
    pub rules: Vec<String>,
    /// Its department's lessons.
    pub lessons: Vec<String>,
    pub preferences: String,
    pub installs: String,
    pub findings: Vec<String>,
    pub git: bool,
    pub resumed: bool,
    pub deps_note: Option<String>,
    pub retry: Option<detect::Retry>,
    pub cwd: PathBuf,
    pub model: String,
    pub effort: String,
}

/// Why the previous attempt is retried, as the last block.
fn with_retry(e: Envelope, retry: &Option<detect::Retry>) -> Envelope {
    match retry {
        Some(r) => e
            .say(r.open)
            .say("Why it is retried is in `retry_reason`.")
            .say(detect::RETRY_WARNING)
            .data("retry_reason", r.reason.as_str()),
        None => e,
    }
}

pub(crate) fn keep_to(e: Envelope, rules: &[String], lessons: &[String]) -> Envelope {
    e.say_if(!rules.is_empty() || !lessons.is_empty(), SAY_KEEP)
        .items("owner_rule", rules.iter().map(String::as_str))
        .items("lesson", lessons.iter().map(String::as_str))
}

/// The piece as its head is told it: title, objective (with what Project direction told the head) and done_when.
fn assignment(t: &Task) -> String {
    format!(
        "{}\n\n{}\n\nDone when: {}",
        t.title, t.objective, t.done_when
    )
}

pub fn head_message(i: &HeadInput) -> Sealed {
    let e = Envelope::new(HEAD_ORDERS)
        .system(crate::work::HOW_TO_ASK)
        .say("`you_are` names your department, its head and its specialties.")
        .say("`owner_language` is the user's language: write each order's title in it.")
        .say(
            "`assignment` is your department's part of the request: its title, its objective with what the \
             project's direction told you, and when it is done.",
        )
        .say("`owners_words`, when present, holds the user's own words for the request, for the nuance.")
        .say(
            "Your department board: each `board_delivery` is what a piece yours waits for delivered, and each \
             `board_open` is another open piece of your department.",
        )
        .say("Each `specialty` is one your starlings can have, as `key: name`; use the key.")
        .say("Each `song` is one a starling can carry, as `ref: name`; give the refs that help, or none.")
        .say(
            "Each `model` is one you may give an order: its ref, name, where it runs, whether it refuses some \
             work, how capable it is and what it costs. `starling_default` is the owner's default for a \
             starling.",
        )
        .say("`preferences`, when present, holds the owner's tool preferences.")
        .say(if i.manual {
            "Working mode: manual."
        } else {
            "Working mode: autopilot."
        })
        .say(if i.may_choose {
            "Your orders may use tools outside the owner's list when the work needs it, saying why."
        } else {
            "Your orders may NOT use tools outside the owner's list."
        })
        .data("you_are", i.you_are.as_str())
        .data("owner_language", i.owner_language.as_str())
        .data("assignment", assignment(&i.piece))
        .data_opt("owners_words", i.piece.request.as_str())
        .items("board_delivery", i.board.delivery.iter().map(String::as_str))
        .items("board_open", i.board.open.iter().map(String::as_str))
        .items("specialty", i.specialties.iter().map(String::as_str))
        .items("song", i.songs.iter().map(String::as_str))
        .items("model", i.models.iter().map(String::as_str))
        .data_opt("starling_default", i.starling_default.as_str())
        .data_opt("preferences", i.preferences.as_str());
    let e = keep_to(e, &i.rules, &i.lessons)
        .say_if(
            !i.findings.is_empty(),
            "Each `finding` is what the user said of an earlier delivery of this piece: your orders must answer it.",
        )
        .items("finding", i.findings.iter().map(String::as_str))
        .say_if(
            !i.unusable.is_empty(),
            "Your previous orders could not be used; each `unusable` says why. Write them again so they can.",
        )
        .items("unusable", i.unusable.iter().map(String::as_str));
    with_retry(e, &i.retry).seal()
}

/// The schema of a head's answer. A list that is empty gives a free string, or no items at all, never an empty enum.
pub fn head_schema(specialties: &[String], songs: &[String], models: &[String]) -> Value {
    let text = json!({"type": "string"});
    let one_of = |list: &[String]| {
        if list.is_empty() {
            json!({"type": "string"})
        } else {
            json!({"type": "string", "enum": list})
        }
    };
    let songs = if songs.is_empty() {
        json!({"type": "array", "maxItems": 0, "items": {"type": "string"}})
    } else {
        json!({"type": "array", "maxItems": MAX_SONGS, "items": {"type": "string", "enum": songs}})
    };
    json!({"type": "object", "additionalProperties": false,
    "required": ["summary", "settled", "needs_user", "orders"],
    "properties": {
        "summary": text, "needs_user": text, "question": crate::work::ask_schema(),
        "settled": {"type": "array", "maxItems": MAX_SETTLED, "items": text},
        "orders": {"type": "array", "minItems": 1, "maxItems": MAX_ORDERS, "items": {
            "type": "object", "additionalProperties": false,
            "required": ["title", "specialty", "starlings", "formation", "rounds", "model", "effort", "location",
                "unrestricted", "songs", "what", "done_when", "files", "why", "delivers", "size", "after"],
            "properties": {
                "title": text,
                "specialty": one_of(specialties),
                "starlings": {"type": "integer", "minimum": 1, "maximum": 1},
                "formation": {"type": "string", "enum": RUNNABLE_FORMATIONS},
                "rounds": {"type": "integer", "minimum": 1, "maximum": MAX_ROUNDS},
                "model": one_of(models),
                "effort": {"type": "string", "enum": crate::settings::EFFORTS},
                "location": {"type": "string", "enum": ["local", "remote"]},
                "unrestricted": {"type": "boolean"},
                "songs": songs,
                "what": text, "done_when": text, "why": text,
                "files": {"type": "array", "maxItems": MAX_FILES, "items": text},
                "delivers": {"type": "string", "enum": DELIVERS},
                "size": {"type": "string", "enum": SIZES},
                "after": {"type": "array", "items": {"type": "integer", "minimum": 1}}
            }
        }}
    }})
}

/// The labels a starling's message may carry: its work order and nothing else.
pub const STARLING_BLOCKS: &[&str] = &[
    "work_order",
    "do",
    "done_when",
    "file",
    "why",
    "song",
    "formation",
    "rounds",
    "input",
    "owner_rule",
    "lesson",
    "preferences",
    "deps_failed",
    "finding",
    "retry_reason",
];

/// The labels a head's message may carry.
pub const HEAD_BLOCKS: &[&str] = &[
    "you_are",
    "owner_language",
    "assignment",
    "owners_words",
    "board_delivery",
    "board_open",
    "specialty",
    "song",
    "model",
    "starling_default",
    "preferences",
    "owner_rule",
    "lesson",
    "finding",
    "unusable",
    "retry_reason",
];

pub fn starling_message(i: &StarlingInput) -> Sealed {
    let o = &i.order;
    let report = o.delivers == "report";
    let e = Envelope::new(if report { REPORTING_STARLING } else { STARLING })
        .system(crate::work::HOW_TO_ASK)
        .say("Your work order: `work_order` says which and who gave it, `do` what to do and `done_when` when it is done.")
        .say("Each `file`, when present, is a project path the order is about.")
        .say("`why`, when present, is why the order is done this way.")
        .say("Each `song`, when present, is know-how to carry while you work.")
        .say("`formation` is how the order's starlings work, and `rounds` how many rounds of fixes it may take.")
        .say(
            "Each `input`, when present, is what an earlier order of the same piece delivered and this one builds \
             on.",
        )
        .say("`preferences`, when present, holds the owner's tool preferences.");
    let e = if report {
        e.say("You cannot change files: the whole delivery goes in `delivery`.")
    } else {
        e.say(match i.installs.as_str() {
            "allowed" => "New tools: you may install what the order needs.",
            "never" => "New tools: never install anything; use what is installed.",
            _ => "New tools: do not install anything yourself; if the order needs a new tool, ask in needs_user.",
        })
    };
    let head = if o.head.trim().is_empty() {
        "the head"
    } else {
        o.head.trim()
    };
    let e = e
        .data(
            "work_order",
            format!(
                "{} from {head} to a starling ({}): {}",
                o.code,
                o.specialty,
                i.title.trim()
            ),
        )
        .data("do", i.what.as_str())
        .data("done_when", i.done_when.as_str())
        .items("file", o.files.iter().map(String::as_str))
        .data_opt("why", o.why.as_str())
        .items("song", i.songs.iter().map(String::as_str))
        .data(
            "formation",
            format!(
                "{}, {} starling{}",
                o.formation,
                o.starlings,
                if o.starlings == 1 { "" } else { "s" }
            ),
        )
        .data(
            "rounds",
            format!("at most {}", o.rounds.clamp(1, MAX_ROUNDS)),
        )
        .items(
            "input",
            i.inputs
                .iter()
                .map(|(code, title, text)| format!("{code} {title}:\n{text}")),
        )
        .data_opt("preferences", i.preferences.as_str());
    let e = keep_to(e, &i.rules, &i.lessons)
        .say_if(!i.git && !report, SAY_NOT_GIT)
        .say_if(i.deps_note.is_some(), crate::deps::DEPS_FAILED)
        .data_opt("deps_failed", i.deps_note.clone().unwrap_or_default())
        .say_if(
            !i.findings.is_empty(),
            "Fix every `finding`: each is one finding from the last review.",
        )
        .items("finding", i.findings.iter().map(String::as_str))
        .say_if(i.resumed && i.git && !report, SAY_RESUMED_GIT)
        .say_if(i.resumed && !i.git && !report, SAY_RESUMED_FILES);
    with_retry(e, &i.retry).seal()
}

pub fn report_schema() -> Value {
    let text = json!({"type": "string"});
    json!({"type": "object", "additionalProperties": false,
        "required": ["summary", "delivery", "needs_user", "backlog"],
        "properties": {"summary": text, "delivery": text, "needs_user": text, "question": crate::work::ask_schema(),
            "backlog": {"type": "array", "items": {"type": "object", "additionalProperties": false,
                "required": ["kind", "title", "details"],
                "properties": {"kind": {"type": "string", "enum": ["idea", "improvement", "bug", "feature"]},
                    "title": text, "details": text}}}}})
}
