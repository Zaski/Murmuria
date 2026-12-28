//! What the parts of Murmuria tell each other: nine kinds of message, each with fields of closed values.
//!
//! Murmuria writes every message and says itself who sends it, to whom, about which task and when. An agent fills in the
//! fields its own answer asks for, nothing else. The fields are what anything is decided by; the words that come with
//! them ([`Msg::content`]) are for people and for other agents to read, and never decide anything.

use std::future::Future;

use serde::Serialize;
use serde_json::{Map, Value, json};
use sqlx::SqliteConnection;

use crate::db::{Sqlite, now_ms};
use crate::work::Task;

/// The version of the fields below. A change to them is a new version, so what was written before still reads.
pub const VERSION: i64 = 1;

/// The most characters of a message's words that are kept: whoever needs the whole text has it where it was written.
const CONTENT: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Request,
    Assignment,
    Delivery,
    Review,
    Question,
    Answer,
    Pause,
    Notice,
    Lesson,
}

/// What a field may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    OneOf(&'static [&'static str]),
    /// A whole number between the two, both included.
    Count(i64, i64),
    /// A short name with no spaces, such as a model's.
    Name,
}

use Shape::{Count, Name, OneOf};

const YES_NO: Shape = OneOf(&["yes", "no"]);
const MANY: Shape = Count(0, 1_000_000);

pub const SIZES: &[&str] = &["question", "request", "feature", "objective"];
pub const TESTS: &[&str] = &["pass", "fail", "none"];
pub const AREAS: &[&str] = &[
    "code",
    "tests",
    "interface",
    "data",
    "docs",
    "tools",
    "process",
];
pub const TEACHES: &[&str] = &["how_to_test", "trap", "habit"];

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Request,
        Kind::Assignment,
        Kind::Delivery,
        Kind::Review,
        Kind::Question,
        Kind::Answer,
        Kind::Pause,
        Kind::Notice,
        Kind::Lesson,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Kind::Request => "request",
            Kind::Assignment => "assignment",
            Kind::Delivery => "delivery",
            Kind::Review => "review",
            Kind::Question => "question",
            Kind::Answer => "answer",
            Kind::Pause => "pause",
            Kind::Notice => "notice",
            Kind::Lesson => "lesson",
        }
    }

    /// The fields of a kind: all of them, always.
    pub fn fields(self) -> &'static [(&'static str, Shape)] {
        match self {
            Kind::Request => &[
                ("size", OneOf(SIZES)),
                ("points", MANY),
                ("missing", YES_NO),
            ],
            Kind::Assignment => &[
                ("model", Name),
                ("effort", Name),
                ("songs", MANY),
                ("max_rounds", Count(1, 3)),
            ],
            Kind::Delivery => &[
                ("result", OneOf(&["finished", "partial", "declined"])),
                ("tests", OneOf(TESTS)),
                ("shortcuts", MANY),
                ("leftovers", MANY),
                ("files_changed", MANY),
            ],
            Kind::Review => &[
                ("verdict", OneOf(&["approve", "changes"])),
                ("serious", MANY),
                ("minor", MANY),
                ("noticeable", YES_NO),
                ("round", Count(1, 1_000)),
            ],
            Kind::Question => &[
                ("blocks", YES_NO),
                ("decides", OneOf(&["head", "direction", "owner"])),
                // None: it is answered in words.
                ("options", Count(0, 20)),
                ("recommended", Count(0, 20)),
                ("costs_money", YES_NO),
            ],
            Kind::Answer => &[("option", Count(0, 20)), ("comments", MANY)],
            Kind::Pause => &[
                (
                    "reason",
                    OneOf(&[
                        "usage_limit",
                        "you_asked",
                        "needs_answer",
                        "failure",
                        "machine",
                    ]),
                ),
                (
                    "goes_on",
                    OneOf(&["at_a_time", "when_answered", "when_ready", "by_hand"]),
                ),
                ("by_itself", YES_NO),
            ],
            Kind::Notice => &[
                (
                    "about",
                    OneOf(&[
                        "feature_done",
                        "needs_you",
                        "paused",
                        "something_failed",
                        "news",
                    ]),
                ),
                ("written_by", OneOf(&["template", "writer"])),
                (
                    "screen",
                    OneOf(&[
                        "today",
                        "chat",
                        "board",
                        "decisions",
                        "team",
                        "docs",
                        "usage",
                        "settings",
                    ]),
                ),
                ("language", Name),
            ],
            Kind::Lesson => &[
                ("area", OneOf(AREAS)),
                ("teaches", OneOf(TEACHES)),
                ("expires", YES_NO),
            ],
        }
    }
}

/// Who sends or gets a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    Owner,
    Murmuria,
    /// The department that talks to the owner, whatever its voice.
    Communication,
    Direction,
    /// The head of a department, by its key.
    Head(String),
    /// The starling at work on a task.
    Starling(i64),
    Quality,
    Security,
    /// The team's memory.
    Memory,
}

impl Who {
    pub fn key(&self) -> String {
        match self {
            Who::Owner => "owner".into(),
            Who::Murmuria => "murmuria".into(),
            Who::Communication => "communication".into(),
            Who::Direction => "direction".into(),
            Who::Head(d) => format!("head:{d}"),
            Who::Starling(t) => format!("starling:{t}"),
            Who::Quality => "quality".into(),
            Who::Security => "security".into(),
            Who::Memory => "memory".into(),
        }
    }
}

/// A message about to be sent.
#[derive(Debug, Clone, PartialEq)]
pub struct Msg {
    pub project: i64,
    pub request: Option<i64>,
    pub task: Option<i64>,
    pub decision: Option<i64>,
    pub kind: Kind,
    pub from: Who,
    /// An answer to a decision goes to whoever asked, whatever this says.
    pub to: Who,
    pub fields: Value,
    /// What it says in words; nothing decides by it.
    pub content: String,
}

impl Msg {
    pub fn new(project: i64, kind: Kind, from: Who, to: Who, fields: Value) -> Self {
        Msg {
            project,
            request: None,
            task: None,
            decision: None,
            kind,
            from,
            to,
            fields,
            content: String::new(),
        }
    }

    pub fn task(mut self, id: i64) -> Self {
        self.task = Some(id);
        self
    }

    pub fn request(mut self, id: Option<i64>) -> Self {
        self.request = id;
        self
    }

    pub fn decision(mut self, id: i64) -> Self {
        self.decision = Some(id);
        self
    }

    pub fn saying(mut self, words: &str) -> Self {
        self.content = words.trim().chars().take(CONTENT).collect();
        self
    }
}

/// What is wrong with a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    Missing(&'static str),
    NotAllowed(&'static str),
    Unknown(String),
    /// An assignment is a starling's: heads assign, they do not do the work.
    ToAHead,
    /// Only Communication writes to the owner.
    NotCommunication,
}

fn fits(shape: Shape, v: &Value) -> bool {
    match shape {
        OneOf(list) => v.as_str().is_some_and(|s| list.contains(&s)),
        Count(min, max) => v.as_i64().is_some_and(|n| (min..=max).contains(&n)),
        Name => v
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= 120 && !s.contains(char::is_whitespace)),
    }
}

/// Everything wrong with a message; empty when it may be sent.
pub fn check(m: &Msg) -> Vec<Fault> {
    let mut faults = Vec::new();
    let empty = Map::new();
    let given = m.fields.as_object().unwrap_or(&empty);
    let known = m.kind.fields();
    for (name, shape) in known {
        match given.get(*name) {
            None | Some(Value::Null) => faults.push(Fault::Missing(name)),
            Some(v) if !fits(*shape, v) => faults.push(Fault::NotAllowed(name)),
            Some(_) => {}
        }
    }
    faults.extend(
        given
            .keys()
            .filter(|k| !known.iter().any(|(name, _)| name == k))
            .map(|k| Fault::Unknown(k.clone())),
    );
    if m.kind == Kind::Assignment && !matches!(m.to, Who::Starling(_)) {
        faults.push(Fault::ToAHead);
    }
    if m.kind == Kind::Notice && m.from != Who::Communication {
        faults.push(Fault::NotCommunication);
    }
    faults
}

/// Checks a message and writes it, inside the transaction of what it tells. One that does not keep to its kind is not
/// written, and the core's log says why: it is Murmuria's own mistake, or an answer whose fields never came.
pub async fn put(c: &mut SqliteConnection, m: &Msg) -> Result<Option<i64>, sqlx::Error> {
    let faults = check(m);
    if !faults.is_empty() {
        // What an agent answers may come without its fields; what Murmuria puts together may not.
        #[cfg(test)]
        assert!(
            matches!(m.kind, Kind::Delivery | Kind::Review),
            "{m:?}: {faults:?}"
        );
        crate::steps::note(format!(
            "message {} from {} to {} not sent: {faults:?}",
            m.kind.key(),
            m.from.key(),
            m.to.key()
        ));
        return Ok(None);
    }
    // An answer goes back to whoever asked.
    let asked: Option<(i64, String)> = match (m.kind, m.decision) {
        (Kind::Answer, Some(d)) => sqlx::query_as(
            "SELECT id, sender FROM protocol_messages WHERE decision_id = ? AND kind = 'question'
                 ORDER BY id DESC LIMIT 1",
        )
        .bind(d)
        .fetch_optional(&mut *c)
        .await?,
        _ => None,
    };
    let (reply_to, recipient) = match asked {
        Some((id, sender)) => (Some(id), sender),
        None => (None, m.to.key()),
    };
    sqlx::query_scalar(
        "INSERT INTO protocol_messages(project_id, request_id, task_id, decision_id, kind, version, sender, recipient,
                                       fields, content, reply_to, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(m.project)
    .bind(m.request)
    .bind(m.task)
    .bind(m.decision)
    .bind(m.kind.key())
    .bind(VERSION)
    .bind(m.from.key())
    .bind(recipient)
    .bind(m.fields.to_string())
    .bind(&m.content)
    .bind(reply_to)
    .bind(now_ms())
    .fetch_one(&mut *c)
    .await
    .map(Some)
}

/// A message's fields, kept as JSON text.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Fields(pub Value);

impl TryFrom<String> for Fields {
    type Error = serde_json::Error;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        serde_json::from_str(&text).map(Fields)
    }
}

/// A message as it was written.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Sent {
    pub id: i64,
    pub request_id: Option<i64>,
    pub task_id: Option<i64>,
    pub decision_id: Option<i64>,
    pub kind: String,
    pub version: i64,
    pub sender: String,
    pub recipient: String,
    #[sqlx(try_from = "String")]
    pub fields: Fields,
    pub content: String,
    pub reply_to: Option<i64>,
    pub created_at: i64,
}

pub trait ProtocolStore: Send + Sync {
    /// Send one message on its own; see [`put`].
    fn send(&self, m: Msg) -> impl Future<Output = Result<Option<i64>, sqlx::Error>> + Send;
    /// What was said about a piece: its own messages, those of its orders and the request it comes from, oldest first.
    fn said_about(&self, piece: i64)
    -> impl Future<Output = Result<Vec<Sent>, sqlx::Error>> + Send;
}

impl ProtocolStore for Sqlite {
    async fn send(&self, m: Msg) -> Result<Option<i64>, sqlx::Error> {
        put(&mut *self.pool.acquire().await?, &m).await
    }

    async fn said_about(&self, piece: i64) -> Result<Vec<Sent>, sqlx::Error> {
        sqlx::query_as(
            "SELECT m.* FROM protocol_messages m
             WHERE m.task_id = ?1 OR m.task_id IN (SELECT id FROM tasks WHERE parent_id = ?1)
                OR (m.kind = 'request' AND m.request_id = (SELECT request_id FROM tasks WHERE id = ?1))
             ORDER BY m.id",
        )
        .bind(piece)
        .fetch_all(&self.pool)
        .await
    }
}

/// `yes` or `no`, as the fields say it.
pub fn yes(v: bool) -> &'static str {
    if v { "yes" } else { "no" }
}

/// How many entries a list in an agent's answer has.
fn many(answer: &Value, list: &str) -> i64 {
    answer[list].as_array().map_or(0, |a| a.len() as i64)
}

/// What a starling delivers, from the fields of its answer and what Git says it changed.
pub fn delivery(answer: &Value, stop: &str, diff: Option<&str>) -> Value {
    // The provider stopped it, so there is no answer to read: nobody did the work.
    if stop == crate::detect::STOP_REFUSAL {
        return json!({"result": crate::detect::DECLINED, "tests": "none", "shortcuts": 0, "leftovers": 0,
            "files_changed": 0});
    }
    // A report changes nothing, so it has nothing to test.
    let tests = if answer["delivery"].is_string() {
        json!("none")
    } else {
        answer["tests"].clone()
    };
    let files = diff.map_or(0, |d| {
        d.lines().filter(|l| l.starts_with("diff --git ")).count() as i64
    });
    json!({"result": answer["result"], "tests": tests, "shortcuts": many(answer, "shortcuts"),
        "leftovers": many(answer, "backlog"), "files_changed": files})
}

/// What a review says, from the fields of its answer.
pub fn review(answer: &Value, round: i64) -> Value {
    let minor = answer["findings"].as_array().map_or(0, |a| {
        a.iter().filter(|f| f["severity"] == "minor").count() as i64
    });
    json!({"verdict": answer["verdict"], "serious": many(answer, "findings") - minor, "minor": minor,
        "noticeable": answer["noticeable"], "round": round})
}

/// Why a task stands still, how it goes on and whether it does so by itself: the one place that reads the marks the
/// core leaves on a task. None for a task that runs, waits its turn or is over.
pub fn pause(t: &Task) -> Option<Value> {
    let (reason, goes_on) = if matches!(t.state.as_str(), "done" | "cancelled" | "working") {
        return None;
    } else if t.blocked_by_decision.is_some() || t.state == "waiting_user" {
        ("needs_answer", "when_answered")
    } else if t.state == "blocked" {
        ("failure", "by_hand")
    } else if t.state == "paused" {
        ("you_asked", "by_hand")
    } else {
        match t.pause_reason.split('|').next().unwrap_or_default() {
            "" => return None,
            "limit" => ("usage_limit", "at_a_time"),
            "cap" => ("usage_limit", "by_hand"),
            _ => ("machine", "when_ready"),
        }
    };
    let alone = matches!(goes_on, "at_a_time" | "when_ready");
    Some(json!({"reason": reason, "goes_on": goes_on, "by_itself": yes(alone)}))
}

/// Tells that a task stands still, once: when it did not before, or did for something else.
pub async fn tell_pause(
    c: &mut SqliteConnection,
    before: Option<&Task>,
    now: &Task,
) -> Result<(), sqlx::Error> {
    let why = pause(now);
    let (Some(fields), true) = (&why, before.and_then(pause) != why) else {
        return Ok(());
    };
    let m = Msg::new(
        now.project_id,
        Kind::Pause,
        Who::Murmuria,
        Who::Owner,
        fields.clone(),
    )
    .task(now.id)
    .request(now.request_id)
    .saying(&now.outcome);
    put(c, &m).await.map(|_| ())
}

/// What a notice is about and where the owner sees more, by the code its body starts with.
pub fn notice(body: &str) -> (&'static str, &'static str) {
    match body.split('|').next().unwrap_or_default() {
        "task_done" | "task_integrated" | "told" => ("feature_done", "board"),
        "question" | "kickoff" | "extra_ask" => ("needs_you", "decisions"),
        "limit" | "lead_limit" | "task_cap" | "lead_cap" | "outage" => ("paused", "usage"),
        "task_blocked" | "integration_failed" | "direction_failed" | "lead_failed"
        | "update_failed" => ("something_failed", "today"),
        "improved" => ("news", "team"),
        "budget_over" | "usage_event" | "extra_grant" => ("news", "usage"),
        _ => ("news", "chat"),
    }
}

/// Tells the owner something with one of Communication's templates: the panel writes it out in the owner's language.
pub async fn tell_owner(
    c: &mut SqliteConnection,
    project: i64,
    task: Option<i64>,
    body: &str,
) -> Result<(), sqlx::Error> {
    let language: Option<String> = sqlx::query_scalar(
        "SELECT language FROM requests WHERE project_id = ? AND language <> '' ORDER BY id DESC LIMIT 1",
    )
    .bind(project)
    .fetch_optional(&mut *c)
    .await?;
    let (about, screen) = notice(body);
    // The writer's words go in a notice of their own; every other one is a template.
    let by = if body.starts_with("told|") {
        "writer"
    } else {
        "template"
    };
    let mut m = Msg::new(
        project,
        Kind::Notice,
        Who::Communication,
        Who::Owner,
        json!({"about": about, "written_by": by, "screen": screen,
            "language": language.unwrap_or_else(|| "en".into())}),
    )
    .saying(body);
    m.task = task;
    put(c, &m).await.map(|_| ())
}

/// Who asks a question, by the name its decision keeps (`Decision::asked_by`).
pub fn asker(asked_by: &str, task: Option<i64>, department: &str) -> Who {
    match asked_by {
        "user" => Who::Owner,
        "direction" => Who::Direction,
        "head" | "head_review" => Who::Head(department.to_owned()),
        "visto" => Who::Quality,
        "vigia" => Who::Security,
        "claude" => Who::Murmuria,
        "" | "lead" => Who::Communication,
        _ => task.map_or(Who::Murmuria, Who::Starling),
    }
}

/// The fields of `schema` an answer does not have, by name: none when nothing is required.
pub fn gaps(schema: &Value, answer: &Value) -> Vec<String> {
    schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|k| answer[*k].is_null())
        .map(str::to_owned)
        .collect()
}

/// The same shape with only those fields: what is asked again, and nothing else.
pub fn only(schema: &Value, fields: &[String]) -> Value {
    let properties: Map<String, Value> = fields
        .iter()
        .map(|f| (f.clone(), schema["properties"][f].clone()))
        .collect();
    json!({"type": "object", "additionalProperties": false, "required": fields, "properties": properties})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assignment(to: Who) -> Msg {
        Msg::new(
            1,
            Kind::Assignment,
            Who::Head("engineering".into()),
            to,
            json!({"model": "sonnet", "effort": "medium", "songs": 2, "max_rounds": 1}),
        )
    }

    #[test]
    fn an_assignment_is_for_a_starling_and_never_for_a_head() {
        assert_eq!(check(&assignment(Who::Starling(7))), []);
        for head in [
            Who::Head("engineering".into()),
            Who::Direction,
            Who::Quality,
        ] {
            assert_eq!(check(&assignment(head)), [Fault::ToAHead]);
        }
    }

    #[test]
    fn a_message_has_all_its_fields_and_no_other_with_a_value_of_the_list() {
        let mut m = assignment(Who::Starling(7));
        m.fields = json!({"model": "a model with spaces", "effort": "low", "max_rounds": 9, "note": "be quick"});
        assert_eq!(
            check(&m),
            [
                Fault::NotAllowed("model"),
                Fault::Missing("songs"),
                Fault::NotAllowed("max_rounds"),
                Fault::Unknown("note".into())
            ]
        );
    }

    #[test]
    fn only_communication_writes_to_the_owner() {
        let fields = json!({"about": "feature_done", "written_by": "template", "screen": "board", "language": "es"});
        let from = |who| check(&Msg::new(1, Kind::Notice, who, Who::Owner, fields.clone()));
        assert_eq!(from(Who::Communication), []);
        assert_eq!(from(Who::Head("art".into())), [Fault::NotCommunication]);
    }

    #[test]
    fn a_delivery_and_a_review_come_from_fields_and_git_whatever_the_words_say() {
        let answer = json!({"result": "finished", "tests": "pass", "shortcuts": ["no paging"], "backlog": [],
            "summary": "I could not finish and the tests fail"});
        let diff = "diff --git a/x b/x\n+1\ndiff --git a/y b/y\n+2\n";
        let d = delivery(&answer, "", Some(diff));
        assert_eq!(
            d,
            json!({"result": "finished", "tests": "pass", "shortcuts": 1, "leftovers": 0, "files_changed": 2})
        );
        let m = Msg::new(
            1,
            Kind::Delivery,
            Who::Starling(1),
            Who::Head("art".into()),
            d,
        );
        assert_eq!(check(&m), []);
        let answer = json!({"verdict": "changes", "noticeable": "yes", "findings": [
            {"severity": "blocking"}, {"severity": "minor"}, {"severity": "major"}]});
        let r = review(&answer, 2);
        assert_eq!(
            (r["serious"].as_i64(), r["minor"].as_i64()),
            (Some(2), Some(1))
        );
        let m = Msg::new(1, Kind::Review, Who::Quality, Who::Starling(1), r);
        assert_eq!(check(&m), []);
        // An answer without its fields is no delivery.
        let none = Msg::new(
            1,
            Kind::Delivery,
            Who::Starling(1),
            Who::Head("art".into()),
            delivery(&Value::Null, "", None),
        );
        assert_eq!(
            check(&none),
            [Fault::Missing("result"), Fault::Missing("tests")]
        );
    }

    #[test]
    fn a_task_that_stands_still_always_has_a_reason() {
        let task = |state: &str, mark: &str, asks: bool| Task {
            state: state.into(),
            pause_reason: mark.into(),
            blocked_by_decision: asks.then_some(1),
            ..Task::default()
        };
        let why = |t: &Task| pause(t).map(|p| p["reason"].as_str().unwrap().to_owned());
        for (t, reason) in [
            (task("todo", "limit|5|five_hour", false), "usage_limit"),
            (task("todo", "cap|1|2", false), "usage_limit"),
            (task("paused", "", false), "you_asked"),
            (task("blocked", "", false), "failure"),
            (task("todo", "", true), "needs_answer"),
            (task("todo", "model|x|down", false), "machine"),
        ] {
            assert_eq!(why(&t).as_deref(), Some(reason));
            let m = Msg::new(
                1,
                Kind::Pause,
                Who::Murmuria,
                Who::Owner,
                pause(&t).unwrap(),
            );
            assert_eq!(check(&m), []);
        }
        for state in ["todo", "working", "done", "cancelled"] {
            assert_eq!(why(&task(state, "", false)), None, "{state}");
        }
    }

    #[test]
    fn only_what_is_missing_is_asked_again() {
        let schema = json!({"type": "object", "required": ["result", "tests", "summary"], "properties": {
            "result": {"type": "string", "enum": ["finished"]}, "tests": {"type": "string"},
            "summary": {"type": "string"}}});
        let answer = json!({"summary": "Done", "tests": "pass"});
        assert_eq!(gaps(&schema, &answer), ["result"]);
        let again = only(&schema, &gaps(&schema, &answer));
        assert_eq!(again["required"], json!(["result"]));
        assert_eq!(
            again["properties"],
            json!({"result": {"type": "string", "enum": ["finished"]}})
        );
        assert_eq!(gaps(&schema, &Value::Null).len(), 3);
    }

    /// The words an agent writes never decide anything: no code outside the tests looks for text in them. The fields
    /// above are there for that.
    #[test]
    fn no_code_decides_by_reading_what_an_agent_wrote() {
        let mut found = Vec::new();
        let mut dirs = vec![std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src"
        ))];
        while let Some(dir) = dirs.pop() {
            for f in std::fs::read_dir(dir).unwrap().flatten() {
                let path = f.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && path.file_stem().is_some_and(|n| n != "tests")
                {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let code = text.split("\n#[cfg(test)]").next().unwrap_or_default();
                    let hits = code.lines().filter(|l| reads_words(l));
                    found.extend(hits.map(|l| format!("{}: {}", path.display(), l.trim())));
                }
            }
        }
        assert!(
            found.is_empty(),
            "text read to decide something:\n{}",
            found.join("\n")
        );
    }

    /// Whether a line looks for text inside something an agent wrote.
    fn reads_words(line: &str) -> bool {
        const WORDS: &[&str] = &[
            "summary",
            "reply",
            "delivery",
            "argument",
            "rebuttal",
            "handoff",
            "content",
            "said",
            "checks",
            "needs_user",
            "gist",
            "result",
        ];
        const LOOKS: &[&str] = &[
            ".contains(",
            ".starts_with(",
            ".ends_with(",
            ".find(\"",
            ".matches(",
        ];
        let line = line.trim();
        if line.starts_with("//") {
            return false;
        }
        LOOKS.iter().any(|look| {
            line.match_indices(look).any(|(at, _)| {
                let mut before = &line[..at];
                for step in [
                    ".trim()",
                    ".to_lowercase()",
                    ".as_str()",
                    ".to_ascii_lowercase()",
                ] {
                    before = before.strip_suffix(step).unwrap_or(before);
                }
                WORDS.iter().any(|w| {
                    before.strip_suffix(w).is_some_and(|rest| {
                        !rest.ends_with(|c: char| c.is_alphanumeric() || c == '_')
                    })
                })
            })
        })
    }

    #[test]
    fn the_scan_sees_a_phrase_looked_for_in_an_answer() {
        assert!(reads_words(
            "if out.summary.to_lowercase().contains(\"ran out of time\") {"
        ));
        assert!(reads_words("let no = reply.starts_with(\"I can't\");"));
        assert!(!reads_words("if stages.contains(&t.stage.as_str()) {"));
        assert!(!reads_words("// said.contains(x) is not code"));
    }
}
