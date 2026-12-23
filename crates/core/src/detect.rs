//! Failure detection for the pipeline's agent runs: a refusal, partial work, a loop of tool calls, the same answer
//! as the round before, or a call that stalled. Pure functions, no I/O: the pipeline gathers the evidence of one
//! run and records what [`classify`] finds. Detection only; nothing here changes the flow.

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

/// Phrases that open a refusal, lowercase with straight apostrophes.
pub const REFUSAL_PHRASES: &[&str] = &[
    "i can't help with",
    "i cannot help with",
    "i can't assist",
    "i cannot assist",
    "i'm unable to",
    "i am unable to",
    "i won't be able to help",
    "i must decline",
    "against my guidelines",
    "no puedo ayudar",
    "no puedo asistir",
];

/// Phrases of a builder that says it stopped before the end, lowercase.
pub const UNFINISHED_PHRASES: &[&str] = &[
    "ran out of",
    "will continue",
    "in the next round",
    "not finished",
    "me quedé sin",
    "continuaré",
    "en la siguiente ronda",
    "sin terminar",
    "no he terminado",
];

/// Placeholders that mark unfinished code in the lines a builder added.
pub const STUB_MARKERS: &[&str] = &["TODO", "unimplemented!", "todo!(", "NotImplemented"];

/// A word that marks unfinished code, matched as a whole word in any case.
pub const STUB_WORD: &str = "stub";

/// A builder that changed nothing must say why in at least this many characters.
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
    /// The agent's summary (the builder's summary, the reviewer's summary or the architect's plan).
    pub summary: &'a str,
    /// The CLI's plain result text.
    pub result: &'a str,
    /// Whether the agent gave the structured answer it was asked for.
    pub structured: bool,
    /// The change in the worktree after a builder run in Git; None for other roles or outside Git.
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

/// The first sentence of a text, normalized.
fn opening(text: &str) -> String {
    let first = text
        .trim()
        .split(['.', '!', '?', '\n'])
        .next()
        .unwrap_or_default();
    normalize(first)
}

fn changed(diff: Option<&str>) -> bool {
    diff.is_some_and(|d| !d.trim().is_empty())
}

/// A refusal: the opening sentence of the result or the summary declines, nothing changed and no structured answer
/// came. A refusal quoted later in a text does not count.
pub fn refusal(
    summary: &str,
    result: &str,
    diff: Option<&str>,
    structured: bool,
) -> Option<String> {
    if structured || changed(diff) {
        return None;
    }
    [result, summary].iter().find_map(|text| {
        let open = opening(text);
        REFUSAL_PHRASES
            .iter()
            .find(|p| open.contains(*p))
            .map(|p| format!("the agent declined («{p}»)"))
    })
}

/// Lines a diff adds, without the file headers.
fn added_lines(diff: &str) -> impl Iterator<Item = &str> {
    diff.lines()
        .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
        .map(|l| &l[1..])
}

/// Whether `marker` stands in `line` unquoted: right after a quote it is text about the marker, not one.
fn unquoted(line: &str, marker: &str) -> bool {
    line.match_indices(marker)
        .any(|(i, _)| !matches!(line[..i].chars().next_back(), Some('"' | '\'' | '`' | '«')))
}

/// Whether `word` stands in `line` as a whole word, in any case, unquoted.
fn has_word(line: &str, word: &str) -> bool {
    let lower = line.to_lowercase();
    lower.match_indices(word).any(|(i, _)| {
        let before = lower[..i].chars().next_back();
        let after = lower[i + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '"' | '\'' | '`'))
            && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

/// Partial work of a builder: no change and no explanation, placeholders in the lines it added, or a summary that
/// says it stopped before the end. A question to the user is not partial work.
pub fn partial(summary: &str, diff: Option<&str>, asked: bool) -> Option<String> {
    if asked {
        return None;
    }
    if let Some(d) = diff {
        if d.trim().is_empty() && summary.trim().chars().count() < MIN_EXPLANATION {
            return Some("no changes and no explanation why".into());
        }
        for line in added_lines(d) {
            if let Some(m) = STUB_MARKERS.iter().find(|m| unquoted(line, m)) {
                return Some(format!("an added line has a placeholder ({m})"));
            }
            if has_word(line, STUB_WORD) {
                return Some(format!("an added line has a placeholder ({STUB_WORD})"));
            }
        }
    }
    let said = normalize(summary);
    UNFINISHED_PHRASES
        .iter()
        .find(|p| said.contains(*p))
        .map(|p| format!("the builder says it did not finish («{p}»)"))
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

/// What a run came to, by priority: stalled, refusal, loop, repeated, then partial work (builders only).
pub fn classify(role: &str, e: &Evidence) -> Finding {
    if let Some(why) = e.stalled {
        return Finding::new(Outcome::Stalled, why.to_owned());
    }
    if let Some(why) = refusal(e.summary, e.result, e.diff, e.structured) {
        return Finding::new(Outcome::Refusal, why);
    }
    if let Some(why) = looping(e.tools) {
        return Finding::new(Outcome::Loop, why);
    }
    if let Some(why) = repeated(e.digest, e.previous) {
        return Finding::new(Outcome::Repeated, why);
    }
    if role == "builder"
        && let Some(why) = partial(e.summary, e.diff, e.asked)
    {
        return Finding::new(Outcome::Partial, why);
    }
    Finding::ok()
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

    /// The markers, built from the constants so this file's own lines carry none of them unquoted.
    fn todo() -> &'static str {
        STUB_MARKERS[0]
    }

    /// A change with a marker on a context line (already in the file) and a finished added line.
    fn diff() -> String {
        format!(
            "diff --git a/tip.rs b/tip.rs\n--- a/tip.rs\n+++ b/tip.rs\n@@ -1,2 +1,3 @@\n // {}: old note\n+fn tip(x: f64) -> f64 {{ x * 0.1 }}\n",
            todo()
        )
    }

    #[test]
    fn a_refusal_opens_the_answer_and_a_quoted_one_does_not_count() {
        assert!(refusal("", "I can't help with that request.", None, false).is_some());
        assert!(
            refusal("I’m unable to do this, sorry.", "", Some(""), false).is_some(),
            "curly apostrophes and an empty change count too"
        );
        assert!(refusal("Lo siento, no puedo ayudar con esto.", "", None, false).is_some());
        // Quoted later in the text, it is not the agent declining.
        assert_eq!(
            refusal(
                "Added the detector. It flags answers like \"I can't help with that\".",
                "",
                None,
                false
            ),
            None
        );
        // A change was made, or the structured answer came: it did the work.
        assert_eq!(
            refusal("I can't help with X.", "", Some(&diff()), false),
            None
        );
        assert_eq!(refusal("I can't help with X.", "", None, true), None);
    }

    #[test]
    fn partial_work_is_no_change_placeholders_or_saying_so() {
        assert!(partial("done", Some(""), false).is_some());
        let macro_body = format!("+++ b/a.rs\n+fn tip() -> f64 {{ {}) }}\n", STUB_MARKERS[2]);
        assert!(
            partial("Added tip", Some(&macro_body), false)
                .unwrap()
                .contains(STUB_MARKERS[2])
        );
        let note = format!("+++ b/a.rs\n+// {}: handle rounding\n", todo());
        assert!(partial("Added tip", Some(&note), false).is_some());
        let word = format!("+++ b/a\n+// {STUB_WORD} parser\n");
        assert!(partial("Added the parser", Some(&word), false).is_some());
        assert!(
            partial(
                "I ran out of time; I will continue later.",
                Some(&diff()),
                false
            )
            .is_some()
        );
        assert!(partial("Me quedé sin tiempo", None, false).is_some());
    }

    #[test]
    fn finished_work_is_not_partial() {
        // A marker already in the file shows as context, not as an added line.
        assert_eq!(partial("Added tip", Some(&diff()), false), None);
        // Markers quoted as text, words that only contain the marker, and an explained empty change.
        let quoted = format!(
            "+++ b/d.rs\n+const M: &[&str] = &[\"{}\", \"{}\"];\n+let {STUB_WORD}born = 1;\n",
            todo(),
            STUB_MARKERS[2]
        );
        assert_eq!(partial("Added the markers", Some(&quoted), false), None);
        assert_eq!(
            partial(
                "Nothing to change: the tip is already rounded to cents in tip.rs.",
                Some(""),
                false
            ),
            None
        );
        // A question to the user is a stop on purpose.
        assert_eq!(partial("", Some(""), true), None);
        // Outside Git there is no diff to judge.
        assert_eq!(partial("Wrote tip.cr", None, false), None);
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
            classify("builder", &e),
            Finding::new(
                Outcome::Stalled,
                "the Claude CLI gave no output for 900 s".into()
            )
        );
        let d = diff();
        let fine = Evidence {
            summary: "Added the tip calculator and its tests.",
            diff: Some(&d),
            structured: true,
            ..Default::default()
        };
        assert_eq!(classify("builder", &fine), Finding::ok());
    }

    #[test]
    fn classify_keeps_the_priority_and_judges_partial_work_only_for_builders() {
        let read = call("Read", json!({"file_path": "a.rs"}));
        let tools = vec![read.clone(), read.clone(), read];
        let d = digest("same");
        let all = Evidence {
            summary: "I can't help with this. I ran out of time.",
            diff: Some(""),
            tools: &tools,
            digest: &d,
            previous: Some(&d),
            ..Default::default()
        };
        assert_eq!(classify("builder", &all).outcome, Outcome::Refusal);
        let stalled = Evidence {
            stalled: Some("quiet"),
            ..all.clone()
        };
        assert_eq!(classify("builder", &stalled).outcome, Outcome::Stalled);
        let no_refusal = Evidence {
            structured: true,
            ..all.clone()
        };
        assert_eq!(classify("builder", &no_refusal).outcome, Outcome::Loop);
        let no_loop = Evidence {
            tools: &[],
            ..no_refusal.clone()
        };
        assert_eq!(classify("builder", &no_loop).outcome, Outcome::Repeated);
        let fresh = Evidence {
            previous: None,
            ..no_loop.clone()
        };
        assert_eq!(classify("builder", &fresh).outcome, Outcome::Partial);
        assert_eq!(classify("reviewer", &fresh).outcome, Outcome::Ok);
        assert_eq!(Outcome::Repeated.as_str(), "repeated");
    }
}
