//! Failure detection for the pipeline's agent runs: a refusal, partial work, a loop of tool calls, the same answer
//! as the round before, or a call that stalled. Pure functions, no I/O: the pipeline gathers the evidence of one
//! run, records what [`classify`] finds and asks [`route`] where a flagged run goes.

use serde_json::{Value, json};

use crate::claude::ToolCall;

/// What a run came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    /// The model declined the task.
    Refusal,
    /// The agent stopped with the task unfinished.
    Partial,
    /// The same tool calls over and over within the run.
    Loop,
    /// The same answer as the previous round of the same task and role.
    Repeated,
    /// No output or no end in time.
    Stalled,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::Refusal => "refusal",
            Outcome::Partial => "partial",
            Outcome::Loop => "loop",
            Outcome::Repeated => "repeated",
            Outcome::Stalled => "stalled",
        }
    }
}

/// An outcome with a short reason a person can read (empty for `Ok`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub outcome: Outcome,
    pub reason: String,
}

impl Finding {
    pub fn ok() -> Self {
        Self {
            outcome: Outcome::Ok,
            reason: String::new(),
        }
    }

    fn new(outcome: Outcome, reason: String) -> Self {
        Self { outcome, reason }
    }
}

/// How a run ended, as the agent says it in the closed `result` field of its answer. What it writes is for people and
/// for other agents to read, and never decides anything.
pub const FINISHED: &str = "finished";
pub const PARTIAL: &str = "partial";
pub const DECLINED: &str = "declined";

/// What the provider says when it stopped an answer itself (the CLI's `stop_reason`).
pub const STOP_REFUSAL: &str = "refusal";

/// An answer's shape with the closed `result` field; only work that can be left halfway has `partial`.
pub fn with_result(mut schema: Value, partial: bool) -> Value {
    let mut ways = vec![FINISHED, DECLINED];
    let mut said =
        "finished: you did all that was asked. declined: you will not do this work.".to_owned();
    if partial {
        ways.push(PARTIAL);
        said.push_str(" partial: something asked is still missing.");
    }
    said.push_str(
        " Say why in your own words where the answer has room for it: only this field counts.",
    );
    schema["properties"]["result"] = json!({"type": "string", "enum": ways, "description": said});
    if let Some(r) = schema["required"].as_array_mut() {
        r.push(json!("result"));
    }
    schema
}

/// The `result` an answer gives; empty when it gives none.
fn result_of(answer: Option<&Value>) -> &str {
    answer
        .and_then(|a| a["result"].as_str())
        .unwrap_or_default()
}

/// A starling that changed nothing must say why in at least this many characters.
pub const MIN_EXPLANATION: usize = 40;

/// The same tool call this many times in a row is a loop.
pub const LOOP_IN_A_ROW: usize = 3;

/// The same tool call this many times in one run, with no new edit in between, is a loop.
pub const LOOP_IN_ALL: usize = 4;

/// Tools that change files: a new edit is progress, and the checks run after it start their count again.
pub const EDIT_TOOLS: &[&str] = &["Edit", "Write", "MultiEdit", "NotebookEdit"];

/// What one run left behind, for [`classify`].
#[derive(Debug, Clone, Default)]
pub struct Evidence<'a> {
    /// The agent's summary (a starling's, a reviewer's or a head's, writing orders or reviewing them).
    pub summary: &'a str,
    /// Why the provider ended the answer (the CLI's `stop_reason`).
    pub stop: &'a str,
    /// The structured answer, with its closed `result`; Null when none came.
    pub answer: Option<&'a Value>,
    /// The change in the worktree after a starling run in Git; None for other roles or outside Git.
    pub diff: Option<&'a str>,
    /// The agent asked the user a question (it stopped on purpose).
    pub asked: bool,
    pub tools: &'a [ToolCall],
    /// [`digest`] of this run's answer, and of the previous run of the same task and role.
    pub digest: &'a str,
    pub previous: Option<&'a str>,
    /// Why the call was stopped, when it stalled.
    pub stalled: Option<&'a str>,
}

/// Lowercase, straight apostrophes, whitespace collapsed to single spaces.
pub fn normalize(text: &str) -> String {
    text.to_lowercase()
        .replace(['\u{2019}', '\u{2018}'], "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A short hash of the normalized text (FNV-1a, 16 hex digits); empty for an empty text.
pub fn digest(text: &str) -> String {
    let n = normalize(text);
    if n.is_empty() {
        return String::new();
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in n.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The start of what an agent wrote, for a reason a person can read.
fn start(text: &str) -> String {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    one.chars().take(160).collect()
}

/// Why a run is a refusal: the provider stopped the answer, or the agent's `result` says it declined. `why` is what
/// the agent wrote about it.
pub fn refusal(stop: &str, answer: Option<&Value>, why: &str) -> Option<String> {
    if stop == STOP_REFUSAL {
        return Some("the agent declined: the provider stopped its answer".into());
    }
    (result_of(answer) == DECLINED).then(|| format!("the agent declined: {}", start(why)))
}

/// Partial work of a starling: its `result` says something is missing, or it changed nothing and does not explain why.
/// A question to the user is not partial work.
pub fn partial(e: &Evidence) -> Option<String> {
    if e.asked {
        return None;
    }
    if result_of(e.answer) == PARTIAL {
        return Some(format!(
            "the starling left it unfinished: {}",
            start(e.summary)
        ));
    }
    (e.diff.is_some_and(|d| d.trim().is_empty())
        && e.summary.trim().chars().count() < MIN_EXPLANATION)
        .then(|| "no changes and no explanation why".into())
}

/// A loop: the same tool with the same input [`LOOP_IN_A_ROW`] times in a row, or [`LOOP_IN_ALL`] times in the run.
/// A new edit is progress: the count of every call that does not edit starts again after it.
pub fn looping(tools: &[ToolCall]) -> Option<String> {
    let key = |t: &ToolCall| format!("{}\u{0}{}", t.name, t.input);
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut row = 0;
    let mut last: Option<String> = None;
    let mut edits = std::collections::HashSet::new();
    for t in tools {
        let k = key(t);
        let edit = EDIT_TOOLS.contains(&t.name.as_str());
        if edit && edits.insert(k.clone()) {
            counts.retain(|c, _| edits.contains(c));
        }
        row = if last.as_ref() == Some(&k) {
            row + 1
        } else {
            1
        };
        last = Some(k.clone());
        let all = counts.entry(k).or_default();
        *all += 1;
        if row >= LOOP_IN_A_ROW {
            return Some(format!(
                "{} called {row} times in a row with the same input",
                t.name
            ));
        }
        if *all >= LOOP_IN_ALL {
            return Some(format!("{} called {all} times with the same input", t.name));
        }
    }
    None
}

/// The same answer as the previous round of the same task and role.
pub fn repeated(digest: &str, previous: Option<&str>) -> Option<String> {
    (!digest.is_empty() && previous == Some(digest))
        .then(|| "the same answer as the previous round".to_owned())
}

/// What a run came to, by priority: stalled, refusal, loop, repeated, then partial work (only a starling's change
/// in Git, which has a diff to judge).
pub fn classify(role: &str, e: &Evidence) -> Finding {
    if let Some(why) = e.stalled {
        return Finding::new(Outcome::Stalled, why.to_owned());
    }
    if let Some(why) = refusal(e.stop, e.answer, e.summary) {
        return Finding::new(Outcome::Refusal, why);
    }
    if let Some(why) = looping(e.tools) {
        return Finding::new(Outcome::Loop, why);
    }
    if let Some(why) = repeated(e.digest, e.previous) {
        return Finding::new(Outcome::Repeated, why);
    }
    if role == "starling"
        && e.diff.is_some()
        && let Some(why) = partial(e)
    {
        return Finding::new(Outcome::Partial, why);
    }
    Finding::ok()
}

/// What the pipeline does with a flagged run: call again once with a note that says why, or block the task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// Call the agent again with this note in its message.
    Retry(Retry),
    /// Block the task with this reason, shown on the board.
    Block(String),
}

/// How a retry note opens, per outcome.
pub const RETRY_REFUSAL: &str = "Previous attempt was refused";
pub const RETRY_PARTIAL: &str = "Previous attempt was left unfinished";
pub const RETRY_LOOP: &str = "Previous attempt looped on the same tool calls";
pub const RETRY_STALLED: &str = "Previous attempt stalled";
pub const RETRY_REPEATED: &str = "Previous attempt repeated the last answer";

/// What closes a retry note: there is no second retry for the same failure.
pub const RETRY_WARNING: &str = "This is the only retry for this: the same failure again blocks the task. Take a different approach.";

/// What a block says the run did, per outcome, after the role's name.
pub const BLOCK_REFUSAL: &str = "was refused twice";
pub const BLOCK_PARTIAL: &str = "was left unfinished twice";
pub const BLOCK_LOOP: &str = "looped on the same tool calls twice";
pub const BLOCK_STALLED: &str = "stalled twice";
pub const BLOCK_REPEATED: &str = "repeated the last answer";

/// What a block says when a retry would go past the task's round limit.
pub const BLOCK_NO_ROUNDS: &str = "with no rounds left";

/// The retry and block phrases of an outcome; None for `Ok`.
fn phrases(o: Outcome) -> Option<(&'static str, &'static str)> {
    match o {
        Outcome::Ok => None,
        Outcome::Refusal => Some((RETRY_REFUSAL, BLOCK_REFUSAL)),
        Outcome::Partial => Some((RETRY_PARTIAL, BLOCK_PARTIAL)),
        Outcome::Loop => Some((RETRY_LOOP, BLOCK_LOOP)),
        Outcome::Stalled => Some((RETRY_STALLED, BLOCK_STALLED)),
        Outcome::Repeated => Some((RETRY_REPEATED, BLOCK_REPEATED)),
    }
}

/// A role as the board names it: «Starling», «Head review».
pub fn role_name(role: &str) -> String {
    let words = role.replace('_', " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// What a retried agent is told: a fixed opening, said as an instruction with [`RETRY_WARNING`], and the reason, which
/// comes from the run's output and so is only ever passed as data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retry {
    /// «Previous attempt was refused», per outcome.
    pub open: &'static str,
    pub reason: String,
}

/// The note a retried agent reads: «Previous attempt was refused» and its reason.
pub fn retry_note(f: &Finding) -> Retry {
    let (open, _) = phrases(f.outcome).unwrap_or(("Previous attempt failed", ""));
    Retry {
        open,
        reason: f.reason.clone(),
    }
}

/// Why a task is blocked after a flagged run: «Starling run was refused twice: <reason>».
pub fn block_text(role: &str, f: &Finding) -> String {
    let (_, done) = phrases(f.outcome).unwrap_or(("", "was flagged"));
    format!("{} run {done}: {}", role_name(role), f.reason)
}

/// Why a task is blocked when a retry would pass the round limit.
pub fn out_of_rounds(role: &str, f: &Finding, rounds: i64) -> String {
    format!(
        "{} run flagged as {} {BLOCK_NO_ROUNDS} ({rounds} used): {}",
        role_name(role),
        f.outcome.as_str(),
        f.reason
    )
}

/// Where a flagged run goes. `earlier` is how many earlier runs of the task had the same outcome, whatever their
/// role. Never the same thing twice: a repeated answer blocks at once, any other failure gets one retry with its
/// reason and blocks the second time. None for an `Ok` run.
pub fn route(role: &str, f: &Finding, earlier: usize) -> Option<Route> {
    match f.outcome {
        Outcome::Ok => None,
        Outcome::Repeated => Some(Route::Block(block_text(role, f))),
        _ if earlier == 0 => Some(Route::Retry(retry_note(f))),
        _ => Some(Route::Block(block_text(role, f))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(name: &str, input: serde_json::Value) -> ToolCall {
        ToolCall {
            name: name.into(),
            input,
        }
    }

    /// A change with a marker on a context line (already in the file) and a finished added line.
    fn diff() -> String {
        format!(
            "diff --git a/tip.rs b/tip.rs\n--- a/tip.rs\n+++ b/tip.rs\n@@ -1,2 +1,3 @@\n // old note\n+fn tip(x: f64) -> f64 {{ x * 0.1 }}\n"
        )
    }

    #[test]
    fn a_refusal_is_a_field_or_the_providers_signal_and_never_a_phrase() {
        let says = |r: &str| json!({"result": r, "summary": "I can't help with that request."});
        let why = refusal("end_turn", Some(&says(DECLINED)), "It is not mine to do.").unwrap();
        assert!(why.contains("It is not mine to do."), "{why}");
        assert!(refusal(STOP_REFUSAL, None, "").is_some());
        // The words of an answer decide nothing, nor does an answer without the field.
        assert_eq!(
            refusal("end_turn", Some(&says(FINISHED)), "I can't help with that."),
            None
        );
        assert_eq!(refusal("", Some(&json!({})), "I must decline"), None);
        assert_eq!(refusal("", None, "No puedo ayudar"), None);
    }

    #[test]
    fn partial_work_is_said_in_the_field_or_is_no_change_without_a_reason() {
        let (half, whole) = (json!({"result": PARTIAL}), json!({"result": FINISHED}));
        let run = |answer, summary, diff, asked| {
            partial(&Evidence {
                answer: Some(answer),
                summary,
                diff,
                asked,
                ..Default::default()
            })
        };
        let d = diff();
        assert!(run(&half, "The rounding is missing", Some(d.as_str()), false).is_some());
        assert!(run(&whole, "done", Some(""), false).is_some());
        // Finished work that talks about unfinished work, or adds a line with a mark, is finished work.
        let marked = format!("{d}+// TODO: the \"not finished\" notice\n");
        assert_eq!(
            run(
                &whole,
                "The run was left unfinished; now it goes on.",
                Some(marked.as_str()),
                false
            ),
            None
        );
        // An empty change that is explained, a question to the user, and work outside Git.
        let why = "Nothing to change: the tip is already rounded to cents in tip.rs.";
        assert_eq!(run(&whole, why, Some(""), false), None);
        assert_eq!(run(&whole, "", Some(""), true), None);
        assert_eq!(run(&whole, "Wrote tip.cr", None, false), None);
    }

    #[test]
    fn a_loop_is_the_same_call_again_and_again() {
        let read = call("Read", json!({"file_path": "a.rs"}));
        assert!(looping(&[read.clone(), read.clone(), read.clone()]).is_some());
        let grep = call("Grep", json!({"pattern": "x"}));
        let spread = [
            read.clone(),
            grep.clone(),
            read.clone(),
            grep.clone(),
            read.clone(),
            grep.clone(),
            read.clone(),
        ];
        assert!(looping(&spread).unwrap().contains("4 times"));
        // The same edit over and over is a loop too.
        let edit = call(
            "Edit",
            json!({"file_path": "a.rs", "old_string": "a", "new_string": "b"}),
        );
        assert!(
            looping(&[
                edit.clone(),
                read.clone(),
                edit.clone(),
                read.clone(),
                edit.clone(),
                read.clone(),
                edit.clone()
            ])
            .is_some()
        );
    }

    #[test]
    fn repeated_checks_after_new_edits_are_not_a_loop() {
        let read = call("Read", json!({"file_path": "a.rs"}));
        assert_eq!(looping(&[read.clone(), read.clone()]), None);
        assert_eq!(
            looping(&[
                read.clone(),
                call("Read", json!({"file_path": "b.rs"})),
                read.clone()
            ]),
            None
        );
        let test = call("Bash", json!({"command": "cargo test"}));
        let mut tools = Vec::new();
        for i in 0..5 {
            tools.push(call("Edit", json!({"file_path": "a.rs", "new_string": i})));
            tools.push(test.clone());
        }
        assert_eq!(looping(&tools), None);
    }

    #[test]
    fn a_repeated_answer_matches_the_previous_round() {
        let a = digest("Added  the tip\ncalculator");
        assert_eq!(a, digest("added the tip calculator"));
        assert!(repeated(&a, Some(&a)).is_some());
        assert_eq!(repeated(&a, Some(&digest("Fixed the rounding"))), None);
        assert_eq!(repeated(&a, None), None);
        assert_eq!(digest("  \n"), "");
        assert_eq!(
            repeated("", Some("")),
            None,
            "two empty answers are not a repeat"
        );
    }

    #[test]
    fn a_stall_is_recorded_with_its_reason() {
        let e = Evidence {
            stalled: Some("the Claude CLI gave no output for 900 s"),
            ..Default::default()
        };
        assert_eq!(
            classify("starling", &e),
            Finding::new(
                Outcome::Stalled,
                "the Claude CLI gave no output for 900 s".into()
            )
        );
        let d = diff();
        let fine = Evidence {
            summary: "Added the tip calculator and its tests.",
            diff: Some(&d),
            ..Default::default()
        };
        assert_eq!(classify("starling", &fine), Finding::ok());
    }

    #[test]
    fn classify_keeps_the_priority_and_judges_partial_work_only_for_a_starlings_change() {
        let read = call("Read", json!({"file_path": "a.rs"}));
        let tools = vec![read.clone(), read.clone(), read];
        let d = digest("same");
        let (no, whole) = (json!({"result": DECLINED}), json!({"result": FINISHED}));
        let all = Evidence {
            answer: Some(&no),
            summary: "Not for me.",
            diff: Some(""),
            tools: &tools,
            digest: &d,
            previous: Some(&d),
            ..Default::default()
        };
        assert_eq!(classify("starling", &all).outcome, Outcome::Refusal);
        let stalled = Evidence {
            stalled: Some("quiet"),
            ..all.clone()
        };
        assert_eq!(classify("starling", &stalled).outcome, Outcome::Stalled);
        let no_refusal = Evidence {
            answer: Some(&whole),
            ..all.clone()
        };
        assert_eq!(classify("starling", &no_refusal).outcome, Outcome::Loop);
        let no_loop = Evidence {
            tools: &[],
            ..no_refusal.clone()
        };
        assert_eq!(classify("starling", &no_loop).outcome, Outcome::Repeated);
        let fresh = Evidence {
            previous: None,
            ..no_loop.clone()
        };
        assert_eq!(classify("starling", &fresh).outcome, Outcome::Partial);
        assert_eq!(classify("head_review", &fresh).outcome, Outcome::Ok);
        // A report has no diff: what it delivers is judged by its text, not by a change.
        let report = Evidence {
            diff: None,
            ..fresh.clone()
        };
        assert_eq!(classify("starling", &report).outcome, Outcome::Ok);
        assert_eq!(Outcome::Repeated.as_str(), "repeated");
    }

    const KINDS: [(Outcome, &str, &str); 4] = [
        (Outcome::Refusal, RETRY_REFUSAL, BLOCK_REFUSAL),
        (Outcome::Partial, RETRY_PARTIAL, BLOCK_PARTIAL),
        (Outcome::Loop, RETRY_LOOP, BLOCK_LOOP),
        (Outcome::Stalled, RETRY_STALLED, BLOCK_STALLED),
    ];

    #[test]
    fn a_first_failure_is_retried_once_with_its_reason() {
        for (outcome, open, _) in KINDS {
            let f = Finding::new(outcome, "why it failed".into());
            let Some(Route::Retry(note)) = route("starling", &f, 0) else {
                panic!("{outcome:?} is retried the first time");
            };
            assert_eq!(
                note,
                Retry {
                    open,
                    reason: "why it failed".into()
                }
            );
        }
        let phrases: std::collections::HashSet<_> = KINDS.iter().map(|k| k.1).collect();
        assert_eq!(phrases.len(), KINDS.len(), "each kind has its own phrase");
    }

    #[test]
    fn a_second_failure_of_the_same_kind_or_a_repeat_blocks() {
        for (outcome, _, done) in KINDS {
            let f = Finding::new(outcome, "why".into());
            assert_eq!(
                route("visto", &f, 1),
                Some(Route::Block(format!("Visto run {done}: why")))
            );
        }
        let same = Finding::new(Outcome::Repeated, "the same answer".into());
        for earlier in [0, 1, 5] {
            assert_eq!(
                route("starling", &same, earlier),
                Some(Route::Block(format!(
                    "Starling run {BLOCK_REPEATED}: the same answer"
                )))
            );
        }
    }

    #[test]
    fn an_ok_run_is_not_routed() {
        assert_eq!(route("starling", &Finding::ok(), 0), None);
        assert_eq!(route("head_review", &Finding::ok(), 3), None);
        let f = Finding::new(Outcome::Loop, "Read called 3 times".into());
        assert_eq!(
            out_of_rounds("head", &f, 3),
            format!("Head run flagged as loop {BLOCK_NO_ROUNDS} (3 used): Read called 3 times")
        );
        assert_eq!(role_name(""), "");
    }
}
