//! The brakes of a work order, as pure rules: only proven serious findings stop it, what is settled is not reopened,
//! a finding that asks for more than the order's bar is minor, a failed round moves the starling to a more capable
//! model, and the head's ruling at the round cap becomes a decision.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::prompt::{ArbitrateOut, OptionText, RuleOut, Verdict};
use crate::detect::normalize;
use crate::orders::fit::{Offered, clean_file, clip};
use crate::providers::{self, Location};
use crate::work::{NewDecision, NewOption};

/// How a finding proves what it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofKind {
    /// A place in a file: `where` is `path:line`, `evidence` the text there.
    Location,
    /// A command the reviewer ran: `where` is the command, `evidence` its output.
    Command,
    /// A passage: `evidence` is the text, `where` the file, `change` or `delivery` it is in.
    Quote,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    pub kind: ProofKind,
    #[serde(rename = "where")]
    pub at: String,
    pub evidence: String,
}

impl Proof {
    pub fn location(at: impl Into<String>, evidence: impl Into<String>) -> Self {
        Self {
            kind: ProofKind::Location,
            at: at.into(),
            evidence: evidence.into(),
        }
    }

    /// How the proof reads next to its finding: «tip.cr:12».
    pub fn line(&self) -> String {
        match self.kind {
            ProofKind::Location => self.at.clone(),
            ProofKind::Command => format!("ran `{}`", clip(&self.at, 120)),
            ProofKind::Quote => format!("quote in {}", self.at),
        }
    }
}

/// What a finding rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// The order's bar is not met.
    Bar,
    /// One of the owner's rules is broken.
    Rule,
    /// A bug, a regression, a secret.
    Defect,
    /// Something the bar does not ask for.
    New,
    Unknown,
}

impl Basis {
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "bar" => Self::Bar,
            "rule" => Self::Rule,
            "defect" => Self::Defect,
            "new" => Self::New,
            _ => Self::Unknown,
        }
    }

    /// As stored; empty when unknown.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bar => "bar",
            Self::Rule => "rule",
            Self::Defect => "defect",
            Self::New => "new",
            Self::Unknown => "",
        }
    }
}

/// A finding as a reviewer wrote it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReviewFinding {
    pub severity: String,
    pub text: String,
    pub basis: String,
    pub proof: Option<Proof>,
}

/// A finding as it is stored.
#[derive(Debug, Clone, PartialEq)]
pub struct NewFinding {
    pub severity: String,
    pub text: String,
    pub proof: Option<Proof>,
    /// It asked to be serious, without a proof that holds.
    pub unproven: bool,
    pub basis: Basis,
    /// head_review, visto, lookout or examiner.
    pub source: &'static str,
    /// The severity it was given, when the brakes lowered it.
    pub asked: String,
}

impl NewFinding {
    /// A finding as it was written, with nothing the brakes added: no proof, basis or source.
    pub fn plain(severity: &str, text: &str) -> Self {
        Self {
            severity: severity.into(),
            text: text.into(),
            proof: None,
            unproven: false,
            basis: Basis::Unknown,
            source: "",
            asked: String::new(),
        }
    }

    /// A possible secret the lookout found: it always blocks.
    pub fn leak(text: String, path: &str, line: usize) -> Self {
        let at = if line > 0 {
            format!("{path}:{line}")
        } else {
            path.to_owned()
        };
        Self {
            severity: "blocking".into(),
            text,
            proof: Some(Proof::location(at, "")),
            unproven: false,
            basis: Basis::Defect,
            source: "lookout",
            asked: String::new(),
        }
    }
}

/// Where a settled line comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettledKind {
    /// A finding of the order a later build fixed.
    Fixed,
    /// A finding left for later.
    Deferred,
    /// A choice the head settled when it wrote the orders.
    Head,
    /// What a debate ruled.
    Ruling,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settled {
    pub text: String,
    pub kind: SettledKind,
}

impl Settled {
    /// How a reviewer reads it.
    pub fn line(&self) -> String {
        let why = match self.kind {
            SettledKind::Fixed => "fixed",
            SettledKind::Deferred => "left for later",
            SettledKind::Head => "decided by the head",
            SettledKind::Ruling => "ruled",
        };
        format!("{why}: {}", self.text)
    }
}

/// What a proof is checked against. `read` gives a project file's text, when the path is one.
pub struct ProofSources<'a> {
    pub read: &'a dyn Fn(&str) -> Option<String>,
    pub diff: &'a str,
    pub delivery: &'a str,
    /// Whether the one who found it could run commands (the head reviewing a change can).
    pub commands: bool,
}

pub struct SiftContext<'a> {
    pub settled: &'a [Settled],
    pub sources: ProofSources<'a>,
    pub source: &'static str,
}

/// A review's findings after the brakes.
#[derive(Debug, Default)]
pub struct Sifted {
    pub kept: Vec<NewFinding>,
    /// The texts dropped because they repeat a settled point.
    pub dropped: Vec<String>,
    /// How many serious findings became minor.
    pub demoted: usize,
}

impl Sifted {
    /// Whether the order must take another round: a serious finding with its proof is left.
    pub fn blocks(&self) -> bool {
        self.kept.iter().any(|f| serious(&f.severity))
    }
}

pub const SETTLED_JACCARD: f64 = 0.6;
pub const SETTLED_CONTAINMENT: f64 = 0.8;
pub const SETTLED_MIN_WORDS: usize = 3;
/// How far from the line it names a location's evidence may be.
pub const LOCATION_SLACK: usize = 3;
/// The shortest quote that proves anything.
pub const MIN_QUOTE: usize = 12;
/// The most settled lines a reviewer reads.
pub const MAX_SETTLED_BLOCK: usize = 30;
const MAX_COMMAND: usize = 300;
pub const STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "are", "was", "not", "but", "should",
    "must", "would", "could", "into", "its", "has", "have", "been", "when", "then", "than", "also",
    "only", "any", "all", "one", "there", "their",
];

fn serious(severity: &str) -> bool {
    matches!(severity, "blocking" | "major")
}

/// A letter without its accent, so «canción» and «cancion» are the same word.
pub fn fold(c: char) -> char {
    match c {
        'á' | 'à' | 'ä' | 'â' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        c => c,
    }
}

/// `path:line`, `path:line-end` or `path:line:col`: the path and the line.
fn location(at: &str) -> Option<(String, usize)> {
    let at = at.trim();
    // The path ends at the first colon a digit follows.
    let (i, _) = at
        .char_indices()
        .find(|&(i, c)| c == ':' && at[i + 1..].starts_with(|d: char| d.is_ascii_digit()))?;
    let (path, rest) = (&at[..i], &at[i + 1..]);
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let line: usize = digits.parse().ok()?;
    let after = &rest[digits.len()..];
    let tail = after
        .strip_prefix(['-', ':'])
        .map_or(after.is_empty(), |n| {
            !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())
        });
    if line == 0 || !tail {
        return None;
    }
    Some((clean_file(path)?, line))
}

/// Whether the change deletes this path.
fn deleted(diff: &str, path: &str) -> bool {
    diff.lines()
        .any(|l| l.starts_with(&format!("diff --git a/{path} ")))
}

/// The change's text without the `+`, `-` and space markers its lines start with.
fn change_text(diff: &str) -> String {
    diff.lines()
        .map(|l| l.strip_prefix(['+', '-', ' ']).unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether a proof holds against what the reviewer saw. A command is never run again: it holds when both its parts
/// are there and the reviewer could run it.
pub fn proven(p: &Proof, s: &ProofSources) -> bool {
    match p.kind {
        ProofKind::Location => {
            let Some((path, line)) = location(&p.at) else {
                return false;
            };
            let Some(text) = (s.read)(&path) else {
                return deleted(s.diff, &path);
            };
            let lines: Vec<&str> = text.lines().collect();
            if line > lines.len() {
                return false;
            }
            let evidence = normalize(&p.evidence);
            if evidence.is_empty() {
                return true;
            }
            let from = (line - 1).saturating_sub(LOCATION_SLACK);
            let to = (line - 1 + LOCATION_SLACK).min(lines.len() - 1);
            normalize(&lines[from..=to].join(" ")).contains(&evidence)
        }
        ProofKind::Command => {
            s.commands
                && !p.at.trim().is_empty()
                && !p.evidence.trim().is_empty()
                && p.at.trim().chars().count() <= MAX_COMMAND
        }
        ProofKind::Quote => {
            let evidence = normalize(&p.evidence);
            if evidence.chars().count() < MIN_QUOTE {
                return false;
            }
            match p.at.trim() {
                "change" => normalize(&change_text(s.diff)).contains(&evidence),
                "delivery" => normalize(s.delivery).contains(&evidence),
                at => {
                    let path = location(at).map(|(p, _)| p).or_else(|| clean_file(at));
                    path.and_then(|p| (s.read)(&p))
                        .is_some_and(|text| normalize(&text).contains(&evidence))
                }
            }
        }
    }
}

/// The words that carry a finding's point: no severity tag, no accents, no short words, numbers or stop words.
pub fn words(text: &str) -> BTreeSet<String> {
    let mut t = text.trim().to_lowercase();
    for tag in ["[blocking]", "[major]", "[minor]"] {
        if let Some(rest) = t.strip_prefix(tag) {
            t = rest.to_owned();
            break;
        }
    }
    let folded: String = t.chars().map(fold).collect();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .filter(|w| !w.chars().all(|c| c.is_ascii_digit()))
        .filter(|w| !STOPWORDS.contains(w))
        .map(str::to_owned)
        .collect()
}

/// Whether two findings make the same point.
pub fn same_point(a: &str, b: &str) -> bool {
    let (a, b) = (words(a), words(b));
    if a.len() < SETTLED_MIN_WORDS || b.len() < SETTLED_MIN_WORDS {
        return !a.is_empty() && a == b;
    }
    let shared = a.intersection(&b).count() as f64;
    let union = a.union(&b).count() as f64;
    let smaller = a.len().min(b.len()) as f64;
    shared / union >= SETTLED_JACCARD || shared / smaller >= SETTLED_CONTAINMENT
}

/// A review's findings through the brakes, in this order: an unknown severity is major; a serious one that asks for
/// more than the bar (basis new) is minor; a serious one without a proof that holds is minor and unproven; one that
/// repeats a settled point is dropped, unless it repeats a fixed one with a command that shows the fix did not hold.
pub fn sift(raw: &[ReviewFinding], cx: &SiftContext) -> Sifted {
    let mut out = Sifted::default();
    for f in raw.iter().filter(|f| !f.text.trim().is_empty()) {
        let mut severity = if ["blocking", "major", "minor"].contains(&f.severity.as_str()) {
            f.severity.clone()
        } else {
            "major".to_owned()
        };
        let basis = Basis::parse(&f.basis);
        let mut asked = String::new();
        let mut unproven = false;
        let holds = f.proof.as_ref().is_some_and(|p| proven(p, &cx.sources));
        if serious(&severity) && basis == Basis::New {
            asked = std::mem::replace(&mut severity, "minor".into());
            out.demoted += 1;
        } else if serious(&severity) && !holds {
            asked = std::mem::replace(&mut severity, "minor".into());
            unproven = true;
            out.demoted += 1;
        }
        let repeats = cx.settled.iter().find(|s| same_point(&s.text, &f.text));
        if let Some(s) = repeats {
            let failing_check = s.kind == SettledKind::Fixed
                && holds
                && f.proof
                    .as_ref()
                    .is_some_and(|p| p.kind == ProofKind::Command);
            if !failing_check {
                out.dropped.push(f.text.trim().to_owned());
                continue;
            }
        }
        out.kept.push(NewFinding {
            severity,
            text: f.text.trim().to_owned(),
            proof: f.proof.clone(),
            unproven,
            basis,
            source: cx.source,
            asked,
        });
    }
    out
}

/// A model as the brakes compare it: where it runs, whether it refuses some work, and its tier.
fn traits(offered: &[Offered], model: &str) -> Option<(&'static str, bool, u8)> {
    if let Some(m) = offered.iter().find(|m| m.model_ref == model) {
        return Some((m.location_key(), m.restricted, m.tier));
    }
    let m = providers::MODELS.iter().find(|m| m.model_ref == model)?;
    let location = match m.location {
        Location::Local => "local",
        Location::Remote => "remote",
    };
    Some((location, m.restricted, m.tier))
}

/// The next more capable model on offer for a starling on `current`: where the order runs (`location`, else where
/// the current model runs), refusing the same work, the lowest tier above the current one, the first in list order
/// on a tie. None at the top. Only offered models count, so it never leaves the owner's plan.
pub fn next_tier<'m>(offered: &'m [Offered], current: &str, location: &str) -> Option<&'m Offered> {
    let (at, restricted, tier) = traits(offered, current.trim())?;
    let location = if location.trim().is_empty() {
        at
    } else {
        location.trim()
    };
    offered
        .iter()
        .filter(|m| m.location_key() == location && m.restricted == restricted && m.tier > tier)
        .min_by_key(|m| m.tier)
}

/// What the ruling decision is about, besides the head's answer.
#[derive(Debug, Clone, Default)]
pub struct RulingFacts {
    pub order_code: String,
    pub piece_title: String,
    pub task_id: i64,
    /// The head's name.
    pub head: String,
    /// A possible secret is still in the change.
    pub secret: bool,
    /// Why the order is at its cap.
    pub why: String,
    /// The open serious findings.
    pub findings: Vec<String>,
}

/// The decision that records a ruling, with why it is asked and what it improves, and the verdict it stands for.
#[derive(Debug, Clone, PartialEq)]
pub struct Ruling {
    pub decision: NewDecision,
    pub why: String,
    pub improves: String,
    pub verdict: Verdict,
}

/// The ruling as a decision: options accept then drop, the head's verdict recommended (drop whenever a secret is
/// left), decided at once in autopilot and open for the owner in manual mode.
pub fn ruling_decision(cx: &RulingFacts, out: &RuleOut, manual: bool) -> Ruling {
    let verdict = if cx.secret {
        Verdict::Drop
    } else {
        out.verdict
    };
    let or = |s: &str, d: String| {
        if s.trim().is_empty() {
            d
        } else {
            s.trim().to_owned()
        }
    };
    let option = |t: &OptionText, v: Verdict, label: &str, summary: &str| NewOption {
        label: or(&t.label, label.into()),
        summary: or(&t.summary, summary.into()),
        pros: t.pros.trim().to_owned(),
        cons: crate::drafts::plain_cons(&t.cons),
        recommended: v == verdict,
        effect: v.effect().into(),
        ..Default::default()
    };
    let head = or(&cx.head, "The head".into());
    let mut context = or(
        &out.context,
        format!(
            "{head} asks: the order {} reached its round cap.",
            cx.order_code
        ),
    );
    context.push_str(&format!("\n\n{}: {}", cx.order_code, cx.why.trim()));
    if !cx.findings.is_empty() {
        context.push('\n');
        for f in &cx.findings {
            context.push_str(&format!("\n- {f}"));
        }
    }
    let options = vec![
        option(
            &out.accept,
            Verdict::Accept,
            "Accept it as it is",
            "Commit the change and send the open findings to the backlog.",
        ),
        option(
            &out.drop,
            Verdict::Drop,
            "Drop it and plan it again",
            "Discard this change; its head plans the work again.",
        ),
    ];
    let decided = (!manual).then(|| options.iter().position(|o| o.recommended).unwrap_or(1));
    Ruling {
        decision: NewDecision {
            title: or(
                &out.title,
                format!("{}: accept or drop at the round cap", cx.order_code),
            ),
            summary: or(
                &out.summary,
                format!("{head} rules on an order the reviews did not approve in time."),
            ),
            context,
            recommendation: or(&out.recommendation, out.reason.trim().to_owned()),
            group: cx.piece_title.trim().to_owned(),
            kind: "process".into(),
            asked_by: "head".into(),
            options,
            decided,
            ruling_task: Some(cx.task_id),
            ..Default::default()
        },
        why: or(&out.why, cx.why.trim().to_owned()),
        improves: out.improves.trim().to_owned(),
        verdict,
    }
}

/// One attempt of a chorus as the pick weighs it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Candidate {
    pub slot: i64,
    /// Out of its rounds without an attempt: it cannot be kept.
    pub failed: bool,
    /// The proven serious faults the others found in it, one entry per examiner's finding.
    pub faults: Vec<String>,
    /// What its own runs cost, in USD.
    pub cost: f64,
}

/// How many different points a list of faults makes: one raised by two examiners counts once.
pub fn unique_points(faults: &[String]) -> usize {
    let mut kept: Vec<&str> = Vec::new();
    for f in faults {
        if !kept.iter().any(|k| same_point(k, f)) {
            kept.push(f);
        }
    }
    kept.len()
}

/// The chorus's attempt to keep: of those that did not fail, the fewest proven serious faults, then the cheaper,
/// then the lower seat. None when every one failed.
pub fn pick(candidates: &[Candidate]) -> Option<i64> {
    candidates
        .iter()
        .filter(|c| !c.failed)
        .map(|c| (unique_points(&c.faults), c.cost, c.slot))
        .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)))
        .map(|(_, _, slot)| slot)
}

/// What the debate decision is about, besides the head's answer.
#[derive(Debug, Clone, Default)]
pub struct DebateFacts {
    pub order_code: String,
    pub piece_title: String,
    pub task_id: i64,
    pub head: String,
    pub positions: [String; 2],
    pub ruling: String,
    pub dissent: String,
}

/// The head's ruling on a debate as a decision: build the ruling (recommended) or drop the order, with both
/// positions, the ruling and the dissent in its context; decided at once in autopilot, open for the owner in manual
/// mode.
pub fn debate_decision(cx: &DebateFacts, out: &ArbitrateOut, manual: bool) -> Ruling {
    let or = |s: &str, d: String| {
        if s.trim().is_empty() {
            d
        } else {
            s.trim().to_owned()
        }
    };
    let option = |t: &OptionText, v: Verdict, label: &str, summary: &str| NewOption {
        label: or(&t.label, label.into()),
        summary: or(&t.summary, summary.into()),
        pros: t.pros.trim().to_owned(),
        cons: crate::drafts::plain_cons(&t.cons),
        recommended: v == Verdict::Accept,
        effect: v.effect().into(),
        ..Default::default()
    };
    let head = or(&cx.head, "The head".into());
    let mut context = or(
        &out.context,
        format!(
            "{head} rules the debate of the order {}: two starlings argued two approaches.",
            cx.order_code
        ),
    );
    for (k, p) in cx.positions.iter().enumerate() {
        context.push_str(&format!("\n\nPosition {}: {}", k + 1, p.trim()));
    }
    context.push_str(&format!("\n\nRuling: {}", cx.ruling.trim()));
    if !cx.dissent.trim().is_empty() {
        context.push_str(&format!("\n\nDissent: {}", cx.dissent.trim()));
    }
    let options = vec![
        option(
            &out.build,
            Verdict::Accept,
            "Build the ruling",
            "A starling builds what the head ruled.",
        ),
        option(
            &out.drop,
            Verdict::Drop,
            "Drop the order",
            "Cancel the order; nothing is built.",
        ),
    ];
    Ruling {
        decision: NewDecision {
            title: or(&out.title, format!("{}: the head's ruling", cx.order_code)),
            summary: or(
                &out.question,
                format!("{head} chose between two approaches to an order."),
            ),
            context,
            recommendation: or(&out.recommendation, out.summary.trim().to_owned()),
            group: cx.piece_title.trim().to_owned(),
            kind: "process".into(),
            asked_by: "head".into(),
            options,
            decided: (!manual).then_some(0),
            ruling_task: Some(cx.task_id),
            ..Default::default()
        },
        why: out.why.trim().to_owned(),
        improves: out.improves.trim().to_owned(),
        verdict: Verdict::Accept,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orders::fit::offered_models;

    fn candidate(slot: i64, faults: &[&str], cost: f64) -> Candidate {
        Candidate {
            slot,
            failed: false,
            faults: faults.iter().map(|f| (*f).to_owned()).collect(),
            cost,
        }
    }

    #[test]
    fn the_attempt_with_the_fewest_proven_faults_is_kept_and_a_tie_goes_to_the_cheaper() {
        // A fault two examiners raise counts once.
        let twice = "The total is not rounded to cents";
        let c = [
            candidate(1, &[twice, "the TOTAL isn't rounded to cents"], 0.5),
            candidate(
                2,
                &["The tip is printed in red", "No test covers the tip"],
                0.1,
            ),
        ];
        assert_eq!(unique_points(&c[0].faults), 1);
        assert_eq!(pick(&c), Some(1));
        // A tie goes to the cheaper one, then the lower seat.
        let c = [
            candidate(1, &[], 0.3),
            candidate(2, &[], 0.2),
            candidate(3, &[], 0.2),
        ];
        assert_eq!(pick(&c), Some(2));
        let c = [candidate(2, &[], 0.0), candidate(1, &[], 0.0)];
        assert_eq!(pick(&c), Some(1));
        // A failed one is never kept, and with every one failed there is none.
        let mut failed = candidate(1, &[], 0.0);
        failed.failed = true;
        assert_eq!(
            pick(&[failed.clone(), candidate(2, &[twice], 1.0)]),
            Some(2)
        );
        assert_eq!(pick(&[failed]), None);
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn a_debate_ruling_becomes_a_decision_that_recommends_building_it() {
        let facts = DebateFacts {
            order_code: "W-3.1".into(),
            piece_title: "Calc".into(),
            task_id: 9,
            head: "Bit".into(),
            positions: ["Use a table".into(), "Use a tree".into()],
            ruling: "Use a table, with the tree's index".into(),
            dissent: "A tree scales better".into(),
        };
        let out = ArbitrateOut {
            title: "¿Tabla o árbol?".into(),
            build: OptionText {
                label: "Construirlo".into(),
                cons: "Usa más tokens; tarda más".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let r = debate_decision(&facts, &out, false);
        let d = &r.decision;
        let effects: Vec<&str> = d.options.iter().map(|o| o.effect.as_str()).collect();
        assert_eq!(effects, ["accept_order", "drop_order"]);
        assert!(d.options[0].recommended && !d.options[1].recommended);
        assert_eq!(d.options[0].label, "Construirlo");
        assert_eq!(d.options[0].cons, "tarda más", "obvious cons go");
        assert_eq!(d.options[1].label, "Drop the order");
        assert_eq!((d.decided, d.ruling_task), (Some(0), Some(9)));
        assert_eq!(d.title, "¿Tabla o árbol?");
        assert_eq!(
            (d.kind.as_str(), d.asked_by.as_str(), d.group.as_str()),
            ("process", "head", "Calc")
        );
        for said in [
            "Use a table",
            "Use a tree",
            "with the tree's index",
            "A tree scales better",
        ] {
            assert!(d.context.contains(said), "{said}: {}", d.context);
        }
        assert_eq!(r.verdict, Verdict::Accept);
        assert_eq!(debate_decision(&facts, &out, true).decision.decided, None);
    }

    fn files(name: &'static str, text: &'static str) -> impl Fn(&str) -> Option<String> {
        move |p: &str| (p == name).then(|| text.to_owned())
    }

    fn sources<'a>(
        read: &'a dyn Fn(&str) -> Option<String>,
        diff: &'a str,
        commands: bool,
    ) -> ProofSources<'a> {
        ProofSources {
            read,
            diff,
            delivery: "The plan has three steps and a rollback.",
            commands,
        }
    }

    fn finding(severity: &str, basis: &str, proof: Option<Proof>) -> ReviewFinding {
        ReviewFinding {
            severity: severity.into(),
            text: "The total is not rounded to cents".into(),
            basis: basis.into(),
            proof,
        }
    }

    const TIP: &str = "a\nb\nc\nd\ntotal = price * 1.15\nf\ng\nh\ni\nj\n";

    #[test]
    fn a_serious_finding_without_proof_is_minor_and_unproven() {
        let read = files("tip.cr", TIP);
        let cx = SiftContext {
            settled: &[],
            sources: sources(&read, "", true),
            source: "head_review",
        };
        let s = sift(&[finding("major", "bar", None)], &cx);
        assert!(!s.blocks());
        assert_eq!(s.demoted, 1);
        let f = &s.kept[0];
        assert_eq!(
            (f.severity.as_str(), f.unproven, f.asked.as_str(), f.source),
            ("minor", true, "major", "head_review")
        );
        // An unknown severity counts as major, and so needs a proof too.
        let s = sift(&[finding("urgent", "bar", None)], &cx);
        assert_eq!(
            (s.kept[0].severity.as_str(), s.kept[0].asked.as_str()),
            ("minor", "major")
        );
    }

    #[test]
    fn a_location_holds_only_where_the_evidence_is() {
        let read = files("tip.cr", TIP);
        let s = sources(
            &read,
            "diff --git a/gone.rs b/gone.rs\ndeleted file mode 100644\n",
            false,
        );
        let at = |w: &str, e: &str| proven(&Proof::location(w, e), &s);
        assert!(at("tip.cr:5", ""));
        assert!(at("tip.cr:5-6", "TOTAL =  price"));
        assert!(at("tip.cr:5:3", "price"));
        // Within three lines either way, not four.
        assert!(at("tip.cr:2", "price * 1.15"));
        assert!(at("tip.cr:8", "price * 1.15"));
        assert!(!at("tip.cr:9", "price * 1.15"));
        assert!(!at("tip.cr:1", "price * 1.15"));
        assert!(!at("tip.cr:5", "price * 2"));
        assert!(!at("missing.cr:1", ""));
        assert!(!at("tip.cr:11", ""), "past the end");
        assert!(!at("tip.cr:0", ""));
        assert!(!at("../tip.cr:1", ""));
        assert!(!at("/etc/tip.cr:1", ""));
        assert!(!at("tip.cr", ""), "no line");
        assert!(at("gone.rs:3", ""), "a file the change deletes");
    }

    #[test]
    fn a_quote_holds_where_it_is_found_and_a_command_only_where_commands_ran() {
        let read = files("tip.cr", TIP);
        let diff = "diff --git a/tip.cr b/tip.cr\n-total = price\n+total = price * 1.15 rounded\n";
        let s = sources(&read, diff, false);
        let quote = |w: &str, e: &str| Proof {
            kind: ProofKind::Quote,
            at: w.into(),
            evidence: e.into(),
        };
        assert!(proven(&quote("change", "total = price * 1.15 rounded"), &s));
        assert!(proven(&quote("tip.cr", "total = price * 1.15"), &s));
        assert!(proven(&quote("tip.cr:5", "total = price * 1.15"), &s));
        assert!(proven(&quote("delivery", "three steps and a rollback"), &s));
        assert!(
            !proven(&quote("change", "price * 1"), &s),
            "under twelve characters"
        );
        assert!(!proven(
            &quote("delivery", "four steps and no rollback"),
            &s
        ));
        let command = |w: &str, e: &str| Proof {
            kind: ProofKind::Command,
            at: w.into(),
            evidence: e.into(),
        };
        assert!(!proven(&command("cargo test", "1 failed"), &s));
        let s = sources(&read, diff, true);
        assert!(proven(&command("cargo test", "1 failed"), &s));
        assert!(!proven(&command("cargo test", " "), &s));
        assert!(!proven(&command("", "1 failed"), &s));
        assert!(!proven(&command(&"x".repeat(301), "1 failed"), &s));
    }

    #[test]
    fn a_new_requirement_is_minor_and_a_proven_defect_stays_blocking() {
        let read = files("tip.cr", TIP);
        let cx = SiftContext {
            settled: &[],
            sources: sources(&read, "", true),
            source: "head_review",
        };
        let at = Some(Proof::location("tip.cr:5", "price"));
        let s = sift(&[finding("blocking", "new", at.clone())], &cx);
        assert!(!s.blocks());
        assert_eq!(
            (
                s.kept[0].severity.as_str(),
                s.kept[0].asked.as_str(),
                s.kept[0].unproven
            ),
            ("minor", "blocking", false)
        );
        let s = sift(&[finding("blocking", "defect", at)], &cx);
        assert!(s.blocks());
        assert_eq!(
            (s.kept[0].severity.as_str(), s.kept[0].basis),
            ("blocking", Basis::Defect)
        );
    }

    #[test]
    fn the_same_point_is_found_whatever_the_wording() {
        assert!(same_point(
            "[major] The total is not rounded to cents (tip.cr:12)",
            "the TOTAL isn't rounded to cents in tip.cr, line 40"
        ));
        assert!(same_point(
            "Canción sin título visible",
            "cancion sin titulo visible"
        ));
        assert!(same_point(
            "The rounding of the total to cents is missing",
            "Rounding of the total to cents missing in the output"
        ));
        assert!(same_point("Typo", "[minor] typo!"));
        assert!(!same_point(
            "The total is not rounded to cents",
            "The tip is printed in red"
        ));
        assert!(!same_point("Typo", "Bug"));
        assert!(!same_point("", ""));
        assert!(
            !same_point("the and for", "the and for"),
            "nothing but stop words"
        );
    }

    #[test]
    fn a_settled_point_is_dropped_unless_a_check_shows_the_fix_failed() {
        let read = files("tip.cr", TIP);
        let settled = [
            Settled {
                text: "[major] The total is not rounded to cents".into(),
                kind: SettledKind::Deferred,
            },
            Settled {
                text: "The tip is printed in red".into(),
                kind: SettledKind::Fixed,
            },
        ];
        let cx = SiftContext {
            settled: &settled,
            sources: sources(&read, "", true),
            source: "head_review",
        };
        let s = sift(
            &[finding(
                "blocking",
                "bar",
                Some(Proof::location("tip.cr:5", "")),
            )],
            &cx,
        );
        assert!(s.kept.is_empty() && !s.blocks());
        assert_eq!(s.dropped, ["The total is not rounded to cents"]);
        let red = |proof: Proof| ReviewFinding {
            severity: "major".into(),
            text: "The tip is still printed in red".into(),
            basis: "bar".into(),
            proof: Some(proof),
        };
        let check = Proof {
            kind: ProofKind::Command,
            at: "crystal spec".into(),
            evidence: "expected plain, got red".into(),
        };
        let s = sift(&[red(check)], &cx);
        assert!(
            s.blocks() && s.dropped.is_empty(),
            "a failing check reopens a fix"
        );
        let s = sift(&[red(Proof::location("tip.cr:5", ""))], &cx);
        assert_eq!(s.dropped.len(), 1, "a location does not");
    }

    #[test]
    fn a_leak_always_blocks_and_never_goes_through_the_sift() {
        let leak = NewFinding::leak("Possible secret".into(), "config.txt", 3);
        assert_eq!(
            (leak.severity.as_str(), leak.source, leak.basis),
            ("blocking", "lookout", Basis::Defect)
        );
        assert_eq!(leak.proof.unwrap().at, "config.txt:3");
    }

    #[test]
    fn the_next_tier_stays_in_the_plan_the_place_and_the_kind() {
        let plan = offered_models("sonnet", &["fable".to_owned()]);
        let next = |m: &str, at: &str| next_tier(&plan, m, at).map(|o| o.model_ref.as_str());
        assert_eq!(next("haiku", "remote"), Some("sonnet"));
        assert_eq!(next("sonnet", "remote"), Some("opus"));
        assert_eq!(next("opus", "remote"), None, "fable is outside the plan");
        let all = offered_models("sonnet", &[]);
        assert_eq!(
            next_tier(&all, "opus", "remote").map(|o| o.model_ref.as_str()),
            Some("fable")
        );
        assert_eq!(
            next("ollama:qwen3.8:27b", "local"),
            None,
            "never a remote model"
        );
        assert_eq!(
            next("ollama:huihui_ai/qwen3.8-abliterated:27b", "local"),
            None
        );
        let full = offered_models("claude-opus-5-5", &[]);
        assert_eq!(next_tier(&full, "claude-opus-5-5", "remote"), None);
        assert_eq!(next("unknown-model", "remote"), None);
        // A restricted model never moves to an unrestricted one, nor back.
        for m in &all {
            if let Some(n) = next_tier(&all, &m.model_ref, m.location_key()) {
                assert_eq!(n.restricted, m.restricted);
                assert!(n.tier > m.tier);
            }
        }
    }

    fn rule(verdict: Verdict) -> RuleOut {
        RuleOut {
            verdict,
            reason: "It works".into(),
            title: "¿Aceptar el pedido?".into(),
            accept: OptionText {
                label: "Aceptar".into(),
                cons: "Usa más tokens; queda un fallo".into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn a_ruling_becomes_a_decision_with_both_effects_and_the_verdict_recommended() {
        let facts = RulingFacts {
            order_code: "W-3.1".into(),
            piece_title: "Calc".into(),
            task_id: 9,
            head: "Bit".into(),
            why: "Not approved at round 3 of 3".into(),
            findings: vec!["[major] wrong rounding".into()],
            secret: false,
        };
        let r = ruling_decision(&facts, &rule(Verdict::Accept), false);
        let d = &r.decision;
        let effects: Vec<&str> = d.options.iter().map(|o| o.effect.as_str()).collect();
        assert_eq!(effects, ["accept_order", "drop_order"]);
        assert!(d.options[0].recommended && !d.options[1].recommended);
        assert_eq!(d.options[0].label, "Aceptar");
        assert_eq!(d.options[0].cons, "queda un fallo", "obvious cons go");
        assert_eq!(d.options[1].label, "Drop it and plan it again");
        assert_eq!((d.decided, d.ruling_task), (Some(0), Some(9)));
        assert_eq!(
            (d.kind.as_str(), d.asked_by.as_str(), d.group.as_str()),
            ("process", "head", "Calc")
        );
        assert!(d.context.contains("wrong rounding") && d.context.contains("round 3 of 3"));
        assert_eq!(r.verdict, Verdict::Accept);

        let manual = ruling_decision(&facts, &rule(Verdict::Accept), true);
        assert_eq!(manual.decision.decided, None);

        let secret = RulingFacts {
            secret: true,
            ..facts
        };
        let r = ruling_decision(&secret, &rule(Verdict::Accept), false);
        assert_eq!((r.verdict, r.decision.decided), (Verdict::Drop, Some(1)));
        assert!(r.decision.options[1].recommended && !r.decision.options[0].recommended);
    }

    #[test]
    fn an_accent_folds_to_its_letter() {
        assert_eq!(
            "canción ñu".chars().map(fold).collect::<String>(),
            "cancion nu"
        );
    }
}
