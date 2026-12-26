//! Visto, Quality's review, which comes after the head's: fresh eyes that read the order and the change as someone who
//! never saw the plan, each through one lens. Pure logic: the prompt, the answer's schema, its parsing and the merge
//! of the lenses' verdicts into one review.

use serde_json::{Value, json};

use crate::claude::Reply;
use crate::detect::{self, normalize};
use crate::envelope::{Envelope, Sealed};
use crate::formation::brakes::{self, NewFinding, ReviewFinding, Settled, Sifted};
use crate::pipeline::ReviewOut;

/// Visto's role in the runs and the source of its findings.
pub const SOURCE: &str = "visto";

/// What a reviewer looks for: each lens is a separate call that judges only its own matter. [`Lens::Craft`] looks for
/// what the last three do, in one call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Lens {
    #[default]
    FreshEyes,
    Performance,
    CleanCode,
    Security,
    Craft,
}

impl Lens {
    /// Every matter in a call of its own.
    pub const ALL: [Lens; 4] = [
        Lens::FreshEyes,
        Lens::Performance,
        Lens::CleanCode,
        Lens::Security,
    ];

    /// The lenses a change of this size is first seen through: a large one through each on its own; any other through
    /// fresh eyes and one look at its craft, since every call reads the whole change again.
    pub fn for_size(size: &str) -> &'static [Lens] {
        if size == "large" {
            &Self::ALL
        } else {
            &[Lens::FreshEyes, Lens::Craft]
        }
    }

    /// The lenses whose serious findings are among these, in seat order: the ones that look again at the fixes.
    pub fn of_serious(findings: &[NewFinding]) -> Vec<Lens> {
        let raised = |l: &Lens| {
            let said = format!("{}: ", l.key());
            findings
                .iter()
                .any(|f| f.severity != "minor" && f.text.starts_with(&said))
        };
        let every = Self::ALL.into_iter().chain([Lens::Craft]);
        every.filter(raised).collect()
    }

    /// Its seat among the order's calls (1 to 4): the key its process is tracked under and its log. The look at the
    /// craft never runs with the lenses it stands for, so it takes the first of their seats.
    pub fn slot(self) -> i64 {
        match self {
            Self::FreshEyes => 1,
            Self::Performance | Self::Craft => 2,
            Self::CleanCode => 3,
            Self::Security => 4,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::FreshEyes => "fresh_eyes",
            Self::Performance => "performance",
            Self::CleanCode => "clean_code",
            Self::Security => "security",
            Self::Craft => "craft",
        }
    }

    /// What this lens asks of the reviewer.
    pub fn instruction(self) -> &'static str {
        match self {
            Self::FreshEyes => {
                "Read the order and the change as someone who never saw the plan: does the change do what `what` \
                 and `done_when` say, would a newcomer understand it, does anything only look done? When it touches \
                 what a person sees or reads, would a demanding product designer accept it: the essential at a \
                 glance, plain messages that say what to do next, the user's place never moved, light and dark \
                 themes and narrow screens?"
            }
            Self::Performance => {
                "Look for needless work, blocking calls on async threads, unbounded growth and repeated I/O."
            }
            Self::CleanCode => {
                "Look for duplication, dead code, unclear names, and a pattern the project already has that the \
                 change ignores."
            }
            Self::Security => {
                "Look for injection, unchecked input, secrets or personal data, and unsafe use of files or \
                 processes."
            }
            Self::Craft => {
                "Look for three things. Performance: needless work, blocking calls on async threads, unbounded growth \
                 and repeated I/O. Clean code: duplication, dead code, unclear names, and a pattern the project \
                 already has that the change ignores. Security: injection, unchecked input, secrets or personal \
                 data, and unsafe use of files or processes."
            }
        }
    }
}

/// What one lens reads. On purpose nothing from the head's assignment, board or reasoning: these are fresh eyes.
#[derive(Debug, Clone, Default)]
pub struct VistoInput {
    pub lens: Lens,
    /// The order's task, for its log and its process.
    pub task: i64,
    pub title: String,
    pub what: String,
    pub done_when: String,
    pub files: Vec<String>,
    /// What the starling said it did.
    pub summary: String,
    /// The change, for a change order.
    pub diff: String,
    /// The delivery, for a report order.
    pub delivery: String,
    pub round: i64,
    pub rounds: i64,
    pub retry: Option<detect::Retry>,
    pub cwd: std::path::PathBuf,
    pub model: String,
    /// low, medium, high, xhigh or max; empty leaves it to the CLI.
    pub effort: String,
}

pub const VISTO: &str = "You are Visto, Murmuria's quality reviewer. A starling finished a work order and the head \
reviewed it; you look at it again with fresh eyes. You read the project's files but change nothing and run nothing. \
Judge only through your lens, the one in `lens`: a fault outside it is not yours to raise. Approve when the change is \
right through your lens; otherwise list findings, each one concrete and fixable, marked blocking, major or minor.
- A blocking or major finding needs proof: where and how to see the fault, as `path:line` plus a failing input, a \
command, or the exact reading that shows it. A serious finding without proof counts as minor.
Only proven serious findings stop the order; minor findings alone never stop an approval.";

pub fn visto_message(i: &VistoInput) -> Sealed {
    let rounds = if i.rounds < 1 {
        i.round.max(1)
    } else {
        i.rounds
    };
    let work_order = format!(
        "{}\n\nwhat: {}\n\ndone_when: {}",
        i.title, i.what, i.done_when
    );
    let e = Envelope::new(VISTO)
        .say("`lens` is the only matter you judge, and what it asks of you.")
        .say("The work order is in `work_order`: its title, what it asks and when it is done.")
        .say("Each `file` is a project path the order is about.")
        .say("`starling_summary` is what the starling says it did.")
        .say("`change`, when present, is the change to review; `delivery`, when present, is the report a starling delivered.")
        .say_if(
            i.diff.trim().is_empty() && i.delivery.trim().is_empty(),
            "There is no change to show: read the files the starling names.",
        )
        .say("`round` is this review's round, out of the most there can be.")
        .data("lens", format!("{}: {}", i.lens.key(), i.lens.instruction()))
        .data("work_order", work_order)
        .items("file", i.files.iter().map(String::as_str))
        .data("starling_summary", i.summary.as_str())
        .data_opt("change", i.diff.as_str())
        .data_opt("delivery", i.delivery.as_str())
        .data("round", format!("{} of {rounds}", i.round));
    crate::pipeline::with_retry(e, &i.retry).seal()
}

pub fn visto_schema() -> Value {
    let text = json!({"type": "string"});
    json!({"type": "object", "additionalProperties": false, "required": ["verdict", "summary", "findings"],
        "properties": {
            "verdict": {"type": "string", "enum": ["approve", "changes"]},
            "summary": text,
            "findings": {"type": "array", "items": {"type": "object", "additionalProperties": false,
                "required": ["severity", "text", "proof"],
                "properties": {
                    "severity": {"type": "string", "enum": ["blocking", "major", "minor"]},
                    "text": text,
                    "proof": text}}}}})
}

/// What one lens answered.
#[derive(Debug, Clone, Default)]
pub struct VistoOut {
    pub approve: bool,
    /// Severity, text and proof of each finding.
    pub findings: Vec<(String, String, String)>,
    pub summary: String,
    pub reply: Reply,
}

pub fn parse_visto(reply: Reply) -> VistoOut {
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().trim().to_owned();
    let findings = reply.structured["findings"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|f| !text(f, "text").is_empty())
                .map(|f| {
                    let severity = text(f, "severity");
                    let severity = if ["blocking", "major", "minor"].contains(&severity.as_str()) {
                        severity
                    } else {
                        "major".to_owned()
                    };
                    (severity, text(f, "text"), text(f, "proof"))
                })
                .collect()
        })
        .unwrap_or_default();
    VistoOut {
        approve: reply.structured["verdict"] == "approve",
        findings,
        summary: text(&reply.structured, "summary"),
        reply,
    }
}

/// The lenses' answers as one review: each finding says its lens and carries its proof; a blocking or major one
/// without proof is minor, since only faults that can be shown count; the same text twice is one finding; the review
/// approves when no serious finding is left. Of the same text twice, the more serious copy is kept, so a blocking
/// finding never hides behind a minor one with its words.
pub fn merge(outs: &[(Lens, VistoOut)]) -> ReviewOut {
    let rank = |s: &str| match s {
        "blocking" => 2,
        "major" => 1,
        _ => 0,
    };
    let mut findings: Vec<ReviewFinding> = Vec::new();
    let mut seen = std::collections::HashMap::new();
    for (lens, out) in outs {
        for (severity, text, proof) in &out.findings {
            let proof = proof.trim();
            let severity = if severity != "minor" && proof.is_empty() {
                "minor"
            } else {
                severity.as_str()
            };
            let mut text = format!("{}: {}", lens.key(), text.trim());
            if !proof.is_empty() {
                text = format!("{text} (proof: {proof})");
            }
            match seen.entry(normalize(&text)) {
                std::collections::hash_map::Entry::Occupied(at) => {
                    let kept: &mut ReviewFinding = &mut findings[*at.get()];
                    if rank(severity) > rank(&kept.severity) {
                        kept.severity = severity.to_owned();
                    }
                }
                std::collections::hash_map::Entry::Vacant(at) => {
                    at.insert(findings.len());
                    findings.push(ReviewFinding {
                        severity: severity.to_owned(),
                        text,
                        ..ReviewFinding::default()
                    });
                }
            }
        }
    }
    let summary = outs
        .iter()
        .filter(|(_, o)| !o.summary.trim().is_empty())
        .map(|(lens, o)| format!("{}: {}", lens.key(), o.summary.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    let mut reply = Reply::default();
    for (_, o) in outs {
        let r = &o.reply;
        reply.tokens_in += r.tokens_in;
        reply.tokens_out += r.tokens_out;
        reply.tokens_cache += r.tokens_cache;
        reply.cost_usd += r.cost_usd;
        reply.duration_ms = reply.duration_ms.max(r.duration_ms);
    }
    ReviewOut {
        approve: findings.iter().all(|f| f.severity == "minor"),
        findings,
        summary,
        reply,
    }
}

/// A merged review's findings as they are stored. Not through [`brakes::sift`]: Visto's proof is free text inside
/// each finding, which [`merge`] already weighed, and `sift` would count every serious one unproven. Only brake 3
/// applies here: a finding that repeats a settled point is dropped.
pub fn settle(review: &ReviewOut, settled: &[Settled]) -> Sifted {
    let mut out = Sifted::default();
    for f in &review.findings {
        // A lens' own words, without the lens it came through and its proof.
        let said = f.text.split_once(": ").map_or(f.text.as_str(), |(_, t)| t);
        let said = said.split(" (proof: ").next().unwrap_or(said);
        if settled.iter().any(|s| brakes::same_point(&s.text, said)) {
            out.dropped.push(f.text.clone());
            continue;
        }
        out.kept.push(NewFinding {
            source: SOURCE,
            ..NewFinding::plain(&f.severity, &f.text)
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::open;

    fn out(approve: bool, findings: &[(&str, &str, &str)]) -> VistoOut {
        VistoOut {
            approve,
            findings: findings
                .iter()
                .map(|(s, t, p)| (s.to_string(), t.to_string(), p.to_string()))
                .collect(),
            summary: "looked".into(),
            reply: Reply::default(),
        }
    }

    #[test]
    fn the_message_holds_the_lens_and_no_assignment_or_board() {
        let m = visto_message(&VistoInput {
            lens: Lens::Security,
            task: 7,
            title: "Tip".into(),
            what: "add a tip".into(),
            done_when: "it runs".into(),
            files: vec!["tip.cr".into()],
            summary: "done".into(),
            diff: "+x".into(),
            round: 1,
            rounds: 2,
            ..VistoInput::default()
        });
        let o = open(m.text()).expect("opens");
        assert!(o.block("lens").unwrap().starts_with("security: "));
        assert_eq!(o.block("file"), Some("tip.cr"));
        assert_eq!(o.block("change"), Some("+x"));
        assert_eq!(o.block("round"), Some("1 of 2"));
        for label in o.labels() {
            assert!(
                !label.contains("assignment") && !label.contains("board"),
                "{label}"
            );
        }
        assert!(o.block("delivery").is_none());
        assert!(m.system().contains("Visto"));
    }

    #[test]
    fn only_a_large_change_is_seen_through_every_lens_on_its_own() {
        assert_eq!(Lens::for_size("large"), Lens::ALL);
        assert_eq!(Lens::for_size("normal"), [Lens::FreshEyes, Lens::Craft]);
        for word in ["erformance", "lean code", "ecurity"] {
            assert!(Lens::Craft.instruction().contains(word), "{word}");
        }
    }

    #[test]
    fn the_lenses_that_found_something_serious_look_again() {
        let f = |severity: &str, text: &str| NewFinding::plain(severity, text);
        let found = [
            f("minor", "fresh_eyes: a comment"),
            f("blocking", "craft: the input is unchecked"),
            f("major", "clean_code: the rule exists already"),
        ];
        assert_eq!(Lens::of_serious(&found), [Lens::CleanCode, Lens::Craft]);
        assert!(Lens::of_serious(&found[..1]).is_empty());
    }

    #[test]
    fn an_unproven_major_finding_becomes_minor_and_does_not_stop() {
        let r = merge(&[(
            Lens::Performance,
            out(false, &[("major", "slow loop", "  ")]),
        )]);
        assert_eq!(r.findings.len(), 1);
        assert_eq!(r.findings[0].severity, "minor");
        assert!(r.approve);
    }

    #[test]
    fn a_proven_blocking_finding_stops_the_approval() {
        let r = merge(&[(
            Lens::Security,
            out(
                false,
                &[("blocking", "injection", "a.rs:3 with input `; rm`")],
            ),
        )]);
        assert!(!r.approve);
        assert_eq!(r.findings[0].severity, "blocking");
        assert!(r.findings[0].text.starts_with("security: injection"));
        assert!(r.findings[0].text.contains("a.rs:3"));
    }

    #[test]
    fn duplicates_collapse() {
        let f = [("minor", "unclear name", "")];
        let r = merge(&[
            (Lens::CleanCode, out(true, &f)),
            (Lens::CleanCode, out(true, &f)),
        ]);
        assert_eq!(r.findings.len(), 1);
    }

    #[test]
    fn of_two_copies_the_more_serious_one_is_kept() {
        let proof = "a.rs:3 with input `x`";
        let r = merge(&[
            (Lens::Security, out(true, &[("minor", "injection", proof)])),
            (
                Lens::Security,
                out(false, &[("blocking", "injection", proof)]),
            ),
        ]);
        assert_eq!(r.findings.len(), 1);
        assert_eq!(r.findings[0].severity, "blocking");
        assert!(!r.approve);
    }

    #[test]
    fn a_finding_that_repeats_a_settled_point_is_dropped_and_the_rest_keep_their_severity() {
        let review = merge(&[(
            Lens::FreshEyes,
            out(
                false,
                &[
                    ("blocking", "the tip rounds down every amount", "tip.cr:4"),
                    ("major", "the error message is shown raw", "tip.cr:9"),
                ],
            ),
        )]);
        let settled = [Settled {
            text: "the tip rounds down every amount".into(),
            kind: brakes::SettledKind::Head,
        }];
        let s = settle(&review, &settled);
        assert_eq!(s.dropped.len(), 1);
        assert_eq!(s.kept.len(), 1);
        assert_eq!(s.kept[0].severity, "major");
        assert_eq!(s.kept[0].source, SOURCE);
        assert!(s.blocks(), "a proven serious finding still takes a round");
    }

    #[test]
    fn all_four_lenses_approving_means_approve() {
        let outs: Vec<_> = Lens::ALL.iter().map(|l| (*l, out(true, &[]))).collect();
        let r = merge(&outs);
        assert!(r.approve);
        assert!(r.findings.is_empty());
        assert_eq!(r.summary.lines().count(), 4);
    }

    #[test]
    fn an_answer_parses() {
        let reply = Reply {
            structured: json!({"verdict": "changes", "summary": "s", "findings": [
                {"severity": "major", "text": "bad", "proof": "a.rs:1"},
                {"severity": "huh", "text": "odd", "proof": ""},
                {"severity": "minor", "text": " ", "proof": ""}]}),
            ..Reply::default()
        };
        let o = parse_visto(reply);
        assert!(!o.approve);
        assert_eq!(o.findings.len(), 2);
        assert_eq!(o.findings[1].0, "major");
        assert_eq!(visto_schema()["required"][0], "verdict");
    }
}
