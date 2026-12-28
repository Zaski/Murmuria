//! What a starling raises for the owner (a question from any pipeline role, a report through the API) is first a
//! hidden draft. The lead rewrites the drafts raised close together in one call, in the owner's format and language;
//! the code checks her version before publishing it to Decisions or Docs, and only then does the chat get its short
//! notice. A call that fails is tried once more; after that the draft is published as it is, marked so, and nothing
//! loops: the attempts are counted in the database, so a restart does not start over.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use crate::api::{AppState, Store};
use crate::claude::{CallError, Reply};
use crate::db::{Sqlite, now_ms};
use crate::envelope::{Envelope, Sealed};
use crate::settings;
use crate::work::{Decision, DecisionStore, Doc, NewDecision, NewDoc, NewOption, Run};

/// How long the writer waits for more drafts before it calls the lead, so drafts raised close together go in one
/// call.
pub const GATHER: Duration = Duration::from_secs(5);
/// How long one writing call may take.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// Calls per draft at most: the first and one retry. Then it is published as it is.
pub const MAX_CALLS: i64 = 2;

/// The key a project's writing call is tracked under in `claude::Procs`: apart from tasks (positive) and the
/// lead's turns (minus the project), so panic stops it too.
pub fn writer_key(project: i64) -> i64 {
    -(1 << 40) - project
}

/// A starling's question as it asked it: its task, its words and the decision it shaped.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DecisionDraft {
    pub task_id: i64,
    #[serde(default)]
    pub text: String,
    pub decision: NewDecision,
    /// A head's ruling on a work order at its round cap: its options accept or drop the order.
    #[serde(default)]
    pub ruling: bool,
    /// The owner's choice for a part a restricted model refused: its options move the part or leave it.
    #[serde(default)]
    pub refusal: bool,
    /// A text the owner approves as it stands (a proposed song): the lead's context must quote it word for word.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub verbatim: String,
}

impl DecisionDraft {
    /// The lead's version of this draft, if it keeps to the owner's format and quotes the verbatim text whole.
    pub fn fit(&self, w: &Written) -> Option<Fitted> {
        let fitted = fit_decision_with(&self.decision, w, self.effects())?;
        quotes(&fitted.decision.context, &self.verbatim).then_some(fitted)
    }

    /// What the draft's options do, in their order: empty for an ordinary question.
    pub fn effects(&self) -> &'static [&'static str] {
        if self.ruling {
            crate::work::RULING_EFFECTS
        } else if self.refusal {
            crate::work::REFUSAL_EFFECTS
        } else {
            crate::work::asker_effects(&self.decision.asked_by).unwrap_or(&[])
        }
    }
}

/// A starling's report as it wrote it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReportDraft {
    pub title: String,
    #[serde(default)]
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftKind {
    Decision,
    Report,
}

/// A draft waiting for the lead: a decision or a doc row with `drafting = 1`.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub kind: DraftKind,
    pub id: i64,
    pub project_id: i64,
    /// Who raised it: the role that asked, or the report's author.
    pub author: String,
    /// Writing calls already made for it.
    pub attempts: i64,
    /// The starling's original, as JSON (`DecisionDraft` or `ReportDraft`).
    pub draft: String,
}

/// One draft as the lead gets it.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftIn {
    /// Its number in the call, from 1.
    pub n: usize,
    pub kind: DraftKind,
    pub author: String,
    pub task_title: String,
    pub task_objective: String,
    /// The owner's own words for the task.
    pub task_request: String,
    /// A question: the starling's words and the decision it shaped.
    pub question: Option<DecisionDraft>,
    pub report: Option<ReportDraft>,
}

/// What one writing call needs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WriteInput {
    pub project_id: i64,
    pub project_name: String,
    /// "Spanish", "English", or empty: the language of the owner's own words.
    pub language: String,
    pub rules: Vec<String>,
    pub drafts: Vec<DraftIn>,
    pub model: String,
    pub effort: String,
}

/// One draft as the lead wrote it for the owner.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Written {
    pub n: i64,
    pub title: String,
    /// A few words for the chat line.
    pub topic: String,
    pub summary: String,
    pub why: String,
    pub improves: String,
    pub context: String,
    pub recommendation: String,
    /// A report's body.
    pub body: String,
    #[serde(deserialize_with = "lenient_options")]
    pub options: Vec<NewOption>,
}

/// The options that can be read; one without a label is dropped rather than losing the whole entry.
fn lenient_options<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<NewOption>, D::Error> {
    let raw = Option::<Vec<Value>>::deserialize(d)?.unwrap_or_default();
    Ok(raw
        .into_iter()
        .filter_map(|v| serde_json::from_value::<NewOption>(v).ok())
        .collect())
}

/// What one writing call gave.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WriteOut {
    pub drafts: Vec<Written>,
    pub env: Reply,
}

pub type WriteFuture<'a> = Pin<Box<dyn Future<Output = Result<WriteOut, CallError>> + Send + 'a>>;

pub const WRITER: &str = "You are Trina, the project lead in Murmuria, a studio where a team of AI agents \
(starlings) builds what the owner asks. Starlings never write to the owner directly: you get their drafts (questions \
and reports) and write each one for the owner, the way a studio's client director presents something to the client \
who hired the studio. Answer one entry per draft, with the draft's number in n.

For a question:
- title: the question in under ten words. topic: a few words naming what it is about, for a one-line chat notice.
- summary: one plain sentence saying who asks (the role, in plain words) and what is at stake.
- why: why it is asked now. improves: what the product gains from settling it.
- If something improves the product, ask how or when to do it (now or later), never whether to do it.
- options: 2 to 4, the recommended one first and marked recommended, each with a label of a few words, a one-line \
summary, details, and honest pros and cons as short phrases separated by «; ». No obvious cons that every change has, \
such as using more usage or tokens. In of, give the number the draft gave that option (1 for the first it lists), \
whatever its new label or place.
- Keep every fact, option and constraint of the draft: change the wording, not the substance. When the draft has no \
options because the owner must provide something (a name, a text, an account), keep it without options.
- recommendation: why the recommended option, in one sentence.
- context: the longer explanation, shown only on request. Plain text, or for a complex question HTML using only these \
pieces: div.card and div.grid of cards (div.card.recommended for the recommended one), span.pill with ok, warn, bad \
or info, div.callout (also .warn or .ok), div.flow with span.arrow between steps, tables to compare, and inline SVG \
diagrams. No scripts, no event attributes, nothing loaded from outside.
- The owner can always choose, comment, reject or let Murmuria decide, so never add an option that only says none \
of these.
- When a draft gives a text to quote word for word, the context quotes it whole and unchanged, in its own language: \
in HTML inside a pre, with <, > and & written as &lt;, &gt; and &amp;. The owner approves that text as it stands.
- body: empty.

For a report: title, topic and body, the report written for the owner, with the same HTML pieces when it has \
structure (findings, steps, comparisons). Keep every finding. Leave summary, why, improves, context, \
recommendation and options empty.

Write everything in the owner's language, in plain words: no jargon, no file names, no secrets, no personal paths, \
no private data. Speak to them as a colleague would: in Spanish «tú», never «usted», and likewise in other languages.";

/// The JSON shape of the writer's answer (Claude Code's structured output).
pub fn schema() -> Value {
    let text = json!({"type": "string"});
    let mut options = crate::work::ask_schema()["properties"]["options"].clone();
    // Which of the draft's options each one is, so what an option does follows it through a new wording.
    options["items"]["properties"]["of"] = json!({"type": "integer"});
    if let Some(required) = options["items"]["required"].as_array_mut() {
        required.push(json!("of"));
    }
    let fields = [
        "n",
        "title",
        "topic",
        "summary",
        "why",
        "improves",
        "context",
        "recommendation",
        "body",
        "options",
    ];
    json!({
        "type": "object", "additionalProperties": false,
        "required": ["drafts"],
        "properties": {
            "drafts": {"type": "array", "items": {
                "type": "object", "additionalProperties": false,
                "required": fields,
                "properties": {
                    "n": {"type": "integer"},
                    "title": text, "topic": text, "summary": text, "why": text, "improves": text,
                    "context": text, "recommendation": text, "body": text,
                    "options": options,
                }
            }}
        }
    })
}

/// The message for one call: the project, the owner's language and rules, then each draft whole, all as data.
pub fn prompt(input: &WriteInput) -> Sealed {
    let mut e = Envelope::new(WRITER)
        .say("`project` names the project.")
        .say(
            "Write in the language named in `language`; when it is empty, in the language of the owner's own words \
             quoted with the drafts (the same for all of them).",
        )
        .say_if(
            !input.rules.is_empty(),
            "Each `owner_rule` is one of the owner's rules for this project: always keep to it.",
        )
        .say(
            "Each `draft` is one starling's draft, with its number, what it is, who raised it, its task, the owner's \
             own words and the draft itself.",
        )
        .data("project", input.project_name.clone())
        .data("language", input.language.clone());
    for r in &input.rules {
        e = e.data("owner_rule", r.clone());
    }
    for d in &input.drafts {
        e = e.data("draft", draft_text(d));
    }
    e.seal()
}

/// One draft as the writer reads it.
fn draft_text(d: &DraftIn) -> String {
    let kind = match d.kind {
        DraftKind::Decision => "a question",
        DraftKind::Report => "a report",
    };
    let mut p = format!("Draft {}: {kind}\n", d.n);
    p.push_str(&format!("Raised by: {}\n", d.author.replace('_', " ")));
    if !d.task_title.trim().is_empty() {
        p.push_str(&format!("Task: {}\n", d.task_title.trim()));
    }
    if !d.task_objective.trim().is_empty() {
        p.push_str(&format!("Task objective:\n{}\n", d.task_objective.trim()));
    }
    if !d.task_request.trim().is_empty() {
        p.push_str(&format!(
            "The owner's own words:\n{}\n",
            d.task_request.trim()
        ));
    }
    if let Some(q) = &d.question {
        if !q.text.trim().is_empty() {
            p.push_str(&format!("The starling's question:\n{}\n", q.text.trim()));
        }
        p.push_str(&format!(
            "The question as it shaped it (JSON):\n{}\n",
            serde_json::to_string_pretty(&q.decision).unwrap_or_default()
        ));
        if !q.verbatim.trim().is_empty() {
            p.push_str(&format!(
                "The text to quote word for word in the context:\n{}\n",
                q.verbatim
            ));
        }
        if !q.decision.options.is_empty() {
            let numbered: Vec<String> = q
                .decision
                .options
                .iter()
                .enumerate()
                .map(|(i, o)| format!("{} {}", i + 1, o.label.trim()))
                .collect();
            p.push_str(&format!(
                "Its options are numbered in this order: {}.\n",
                numbered.join("; ")
            ));
        }
    }
    if let Some(r) = &d.report {
        p.push_str(&format!("Report title: {}\n", r.title.trim()));
        p.push_str(&format!("Report body:\n{}\n", r.body.trim()));
    }
    p
}

/// The writer's entries, as far as they can be read: missing fields are empty, unreadable entries are left out.
pub fn parse(structured: &Value) -> Vec<Written> {
    structured
        .get("drafts")
        .and_then(Value::as_array)
        .map(|all| {
            all.iter()
                .filter_map(|v| serde_json::from_value::<Written>(v.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

// ---- The owner's format, checked by the code ------------------------------------------------------------------

/// Whether a piece of HTML (or plain text) is safe to show: no scripts, frames, plugins, links to other documents,
/// event attributes or anything loaded from outside. A plain scan, case-insensitive.
pub fn clean_html(text: &str) -> bool {
    let lower = text.to_lowercase();
    const BANNED: &[&str] = &[
        "<script",
        "<iframe",
        "<object",
        "<embed",
        "<link",
        "<meta",
        "<base",
        "javascript:",
        "@import",
    ];
    if BANNED.iter().any(|b| lower.contains(b)) {
        return false;
    }
    if has_event_attribute(&lower) {
        return false;
    }
    !(loads_from_outside(&lower, "src") || loads_from_outside(&lower, "url("))
}

/// An `on…=` attribute inside a tag.
fn has_event_attribute(lower: &str) -> bool {
    let mut rest = lower;
    while let Some(start) = rest.find('<') {
        let tag = &rest[start + 1..];
        let end = tag.find('>').unwrap_or(tag.len());
        let inside = &tag[..end];
        let bytes = inside.as_bytes();
        for i in 1..bytes.len() {
            let before = bytes[i - 1];
            if !(before.is_ascii_whitespace()
                || before == b'/'
                || before == b'"'
                || before == b'\'')
            {
                continue;
            }
            let after = &inside[i..];
            if let Some(name) = after.strip_prefix("on") {
                let letters = name.bytes().take_while(u8::is_ascii_alphabetic).count();
                if letters > 0 && name[letters..].trim_start().starts_with('=') {
                    return true;
                }
            }
        }
        rest = &tag[end..];
    }
    false
}

/// `src=` (also `srcset=`) or `url(` pointing to another site.
fn loads_from_outside(lower: &str, what: &str) -> bool {
    let mut rest = lower;
    while let Some(at) = rest.find(what) {
        let mut tail = &rest[at + what.len()..];
        if what == "src" {
            tail = tail.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            tail = tail.trim_start();
            let Some(after) = tail.strip_prefix('=') else {
                rest = &rest[at + what.len()..];
                continue;
            };
            tail = after;
        }
        let tail = tail
            .trim_start()
            .trim_start_matches(['"', '\''])
            .trim_start();
        if tail.starts_with("http:") || tail.starts_with("https:") || tail.starts_with("//") {
            return true;
        }
        rest = &rest[at + what.len()..];
    }
    false
}

/// The cons without the ones every change has (more usage, more tokens).
pub fn plain_cons(cons: &str) -> String {
    const OBVIOUS: &[&str] = &["token", "más uso", "mas uso", "more usage", "uses more"];
    cons.split(';')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .filter(|c| {
            let l = c.to_lowercase();
            !OBVIOUS.iter().any(|o| l.contains(o))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// A decision as the lead wrote it, checked: ready to publish.
#[derive(Debug, Clone, PartialEq)]
pub struct Fitted {
    pub decision: NewDecision,
    pub why: String,
    pub improves: String,
    pub topic: String,
}

/// The lead's version of a question, if it keeps to the owner's format: a title, a summary, why and what it
/// improves; 2 to 4 options with exactly one recommended, placed first, and a recommendation (unless the draft was a
/// question answered in words and the version keeps it so); safe HTML. Who asks, the kind, the group and the
/// weight stay the draft's. None sends the draft to the retry.
pub fn fit_decision(draft: &NewDecision, w: &Written) -> Option<Fitted> {
    fit_decision_with(
        draft,
        w,
        crate::work::asker_effects(&draft.asked_by).unwrap_or(&[]),
    )
}

/// [`fit_decision`] for a draft whose options do `effects`, in their order.
pub fn fit_decision_with(
    draft: &NewDecision,
    w: &Written,
    effects: &[&'static str],
) -> Option<Fitted> {
    let t = |s: &str| s.trim().to_owned();
    let (title, summary, why, improves) = (t(&w.title), t(&w.summary), t(&w.why), t(&w.improves));
    if [&title, &summary, &why, &improves]
        .iter()
        .any(|s| s.is_empty())
    {
        return None;
    }
    let mut options: Vec<NewOption> = w
        .options
        .iter()
        .filter(|o| !o.label.trim().is_empty())
        .take(4)
        .cloned()
        .collect();
    let free = draft.options.is_empty() && options.is_empty();
    if !free {
        if options.len() < 2 || w.recommendation.trim().is_empty() {
            return None;
        }
        let first = options.iter().position(|o| o.recommended)?;
        let chosen = options.remove(first);
        options.iter_mut().for_each(|o| o.recommended = false);
        options.insert(0, chosen);
    }
    if !clean_html(&w.context) || !options.iter().all(|o| clean_html(&o.body)) {
        return None;
    }
    // What an option does (the integrator's keep or discard) belongs to the draft's option, found by its number,
    // never by its label: the lead may word and order them as it likes, but each must say which it is.
    if !effects.is_empty() {
        let mut seen: Vec<i64> = options.iter().map(|o| o.of).collect();
        seen.sort_unstable();
        seen.dedup();
        let valid = |n: i64| n >= 1 && (n as usize) <= effects.len();
        // Both choices must reach the owner: every effect is covered exactly once.
        if seen.len() != options.len()
            || seen.len() != effects.len()
            || !seen.iter().all(|&n| valid(n))
        {
            return None;
        }
    }
    for o in &mut options {
        o.label = t(&o.label);
        o.cons = plain_cons(&o.cons);
        o.effect = if effects.is_empty() {
            String::new()
        } else {
            effects[(o.of - 1) as usize].to_owned()
        };
        // A picture the starling attached stays with its option.
        if o.media.trim().is_empty() {
            o.media = draft
                .options
                .iter()
                .find(|d| d.label.trim().to_lowercase() == o.label.to_lowercase())
                .map(|d| d.media.clone())
                .unwrap_or_default();
        }
    }
    Some(Fitted {
        decision: NewDecision {
            request_id: None,
            for_task: None,
            purpose: String::new(),
            basis: String::new(),
            title,
            options,
            group: draft.group.clone(),
            context: t(&w.context),
            iterates: None,
            kind: draft.kind.clone(),
            summary,
            recommendation: t(&w.recommendation),
            asked_by: draft.asked_by.clone(),
            decided: None,
            backlog_id: None,
            ruling_task: draft.ruling_task,
        },
        why,
        improves,
        topic: t(&w.topic),
    })
}

/// Whether `context` quotes `text` whole, word for word: as plain text, or as HTML once its tags are dropped and
/// its entities read. Only the spacing may differ. An empty text is always quoted.
pub fn quotes(context: &str, text: &str) -> bool {
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let want = words(text);
    want.is_empty() || words(context).contains(&want) || words(&html_text(context)).contains(&want)
}

/// The text a piece of HTML shows: tags dropped (a block tag leaves a space), the common entities read.
fn html_text(html: &str) -> String {
    const BLOCKS: &[&str] = &[
        "br", "p", "div", "pre", "li", "ul", "ol", "tr", "td", "th", "table", "h1", "h2", "h3",
        "h4", "h5", "h6",
    ];
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            rest = &rest[open..];
            break;
        };
        let tag = &rest[open + 1..open + close];
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        if BLOCKS.contains(&name.as_str()) {
            out.push(' ');
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&#x27;", "'"),
        ("&nbsp;", " "),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(out, |s, (entity, plain)| s.replace(entity, plain))
}

/// The lead's version of a report, if it has a title, a body and safe HTML.
pub fn fit_report(w: &Written) -> Option<(String, String)> {
    let (title, body) = (w.title.trim(), w.body.trim());
    (!title.is_empty() && !body.is_empty() && clean_html(body))
        .then(|| (title.to_owned(), body.to_owned()))
}

// ---- The store --------------------------------------------------------------------------------------------------

pub trait DraftStore: Clone + Send + Sync + 'static {
    /// The project's drafts, the oldest first.
    fn pending_drafts(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<Draft>, sqlx::Error>> + Send;
    /// The projects with drafts waiting.
    fn draft_projects(&self) -> impl Future<Output = Result<Vec<i64>, sqlx::Error>> + Send;
    /// One more writing call for each of these drafts, counted before it is made.
    fn count_draft_attempt(
        &self,
        drafts: &[Draft],
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// Publishes a question: with the lead's version, or as the starling wrote it (None). None back when it was
    /// no longer a draft (published already).
    fn publish_decision(
        &self,
        id: i64,
        written: Option<&Fitted>,
    ) -> impl Future<Output = Result<Option<Decision>, sqlx::Error>> + Send;
    /// Publishes a report the same way, with the lead's title and body or as it was.
    fn publish_report(
        &self,
        id: i64,
        written: Option<(String, String)>,
    ) -> impl Future<Output = Result<Option<Doc>, sqlx::Error>> + Send;
    /// Stores a starling's report as a hidden draft.
    fn add_report_draft(
        &self,
        project: i64,
        d: NewDoc,
    ) -> impl Future<Output = Result<Doc, sqlx::Error>> + Send;
}

impl DraftStore for Sqlite {
    async fn pending_drafts(&self, project: i64) -> Result<Vec<Draft>, sqlx::Error> {
        let rows: Vec<(String, i64, i64, String, i64, String)> = sqlx::query_as(
            "SELECT kind, id, project_id, author, attempts, draft FROM (
               SELECT 'decision' AS kind, id, project_id, asked_by AS author, write_attempts AS attempts, draft,
                 created_at
               FROM decisions WHERE project_id = ?1 AND drafting = 1
               UNION ALL
               SELECT 'report', id, project_id, author, write_attempts, draft, created_at
               FROM docs WHERE project_id = ?1 AND drafting = 1
             ) ORDER BY created_at, id",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(kind, id, project_id, author, attempts, draft)| Draft {
                kind: if kind == "report" {
                    DraftKind::Report
                } else {
                    DraftKind::Decision
                },
                id,
                project_id,
                author,
                attempts,
                draft,
            })
            .collect())
    }

    async fn draft_projects(&self) -> Result<Vec<i64>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT project_id FROM decisions WHERE drafting = 1
             UNION SELECT project_id FROM docs WHERE drafting = 1",
        )
        .fetch_all(&self.pool)
        .await
    }

    async fn count_draft_attempt(&self, drafts: &[Draft]) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        for d in drafts {
            let sql = match d.kind {
                DraftKind::Decision => {
                    "UPDATE decisions SET write_attempts = write_attempts + 1 WHERE id = ?"
                }
                DraftKind::Report => {
                    "UPDATE docs SET write_attempts = write_attempts + 1 WHERE id = ?"
                }
            };
            sqlx::query(sql).bind(d.id).execute(&mut *tx).await?;
        }
        tx.commit().await
    }

    async fn publish_decision(
        &self,
        id: i64,
        written: Option<&Fitted>,
    ) -> Result<Option<Decision>, sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let changed = match written {
            Some(f) => {
                let d = &f.decision;
                let n = sqlx::query(
                    "UPDATE decisions SET title = ?, summary = ?, context = ?, recommendation = ?, why = ?,
                       improves = ?, written_by = 'trina', drafting = 0, updated_at = ?
                     WHERE id = ? AND drafting = 1",
                )
                .bind(&d.title)
                .bind(&d.summary)
                .bind(&d.context)
                .bind(&d.recommendation)
                .bind(&f.why)
                .bind(&f.improves)
                .bind(now)
                .bind(id)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                if n > 0 {
                    sqlx::query("DELETE FROM decision_options WHERE decision_id = ?")
                        .bind(id)
                        .execute(&mut *tx)
                        .await?;
                    for o in &d.options {
                        sqlx::query(
                            "INSERT INTO decision_options(decision_id, label, pros, cons, body, media, summary,
                               recommended, effect)
                             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                        )
                        .bind(id)
                        .bind(o.label.trim())
                        .bind(o.pros.trim())
                        .bind(o.cons.trim())
                        .bind(o.body.trim())
                        .bind(o.media.trim())
                        .bind(o.summary.trim())
                        .bind(o.recommended)
                        .bind(&o.effect)
                        .execute(&mut *tx)
                        .await?;
                    }
                }
                n
            }
            None => sqlx::query(
                "UPDATE decisions SET written_by = 'draft', drafting = 0, updated_at = ?
                 WHERE id = ? AND drafting = 1",
            )
            .bind(now)
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected(),
        };
        if changed == 0 {
            tx.rollback().await?;
            return Ok(None);
        }
        tx.commit().await?;
        self.decision(id).await
    }

    async fn publish_report(
        &self,
        id: i64,
        written: Option<(String, String)>,
    ) -> Result<Option<Doc>, sqlx::Error> {
        let now = now_ms();
        match written {
            Some((title, body)) => {
                sqlx::query_as(
                    "UPDATE docs SET title = ?, body = ?, written_by = 'trina', drafting = 0, updated_at = ?
                     WHERE id = ? AND drafting = 1 RETURNING *",
                )
                .bind(title)
                .bind(body)
                .bind(now)
                .bind(id)
                .fetch_optional(&self.pool)
                .await
            }
            None => {
                sqlx::query_as(
                    "UPDATE docs SET written_by = 'draft', drafting = 0, updated_at = ?
                     WHERE id = ? AND drafting = 1 RETURNING *",
                )
                .bind(now)
                .bind(id)
                .fetch_optional(&self.pool)
                .await
            }
        }
    }

    async fn add_report_draft(&self, project: i64, d: NewDoc) -> Result<Doc, sqlx::Error> {
        let now = now_ms();
        let draft = ReportDraft {
            title: d.title.trim().to_owned(),
            body: d.body.trim().to_owned(),
        };
        sqlx::query_as(
            "INSERT INTO docs(project_id, kind, title, body, author, created_at, updated_at, drafting, draft)
             VALUES (?, 'report', ?, ?, ?, ?, ?, 1, ?) RETURNING *",
        )
        .bind(project)
        .bind(&draft.title)
        .bind(&draft.body)
        .bind(d.author.trim())
        .bind(now)
        .bind(now)
        .bind(serde_json::to_string(&draft).unwrap_or_default())
        .fetch_one(&self.pool)
        .await
    }
}

// ---- The writer -------------------------------------------------------------------------------------------------

/// Write the project's drafts until none is left, unless a writer is already on them. Each pass waits `st.gather`
/// first, so drafts raised close together go in one call.
pub fn spawn_writer<S: Store>(st: AppState<S>, project: i64) {
    let started = st
        .writing
        .lock()
        .map(|mut w| w.insert(project))
        .unwrap_or(false);
    if !started {
        return;
    }
    tokio::spawn(async move {
        let mut stuck = false;
        loop {
            tokio::time::sleep(st.gather).await;
            let drafts = st.store.pending_drafts(project).await.unwrap_or_default();
            if drafts.is_empty() {
                break;
            }
            // Nothing could be published (the database refuses): stop rather than spin.
            if write_drafts(&st, project, drafts).await == 0 {
                stuck = true;
                break;
            }
        }
        if let Ok(mut w) = st.writing.lock() {
            w.remove(&project);
        }
        // A draft raised between the last look and now.
        if !stuck
            && !st
                .store
                .pending_drafts(project)
                .await
                .unwrap_or_default()
                .is_empty()
        {
            spawn_writer(st, project);
        }
    });
}

/// The owner's language for the writer: the panel's language, or empty for the owner's own words.
fn language(all: &[settings::Effective]) -> String {
    match all
        .iter()
        .find(|e| e.key == "ui.language")
        .and_then(|e| e.value.as_str())
    {
        Some("es") => "Spanish".into(),
        Some("en") => "English".into(),
        _ => String::new(),
    }
}

fn error_text(e: &CallError) -> String {
    match e {
        CallError::NotInstalled => "the Claude Code CLI is not installed".into(),
        CallError::Limit(t) => format!("limit: {t}"),
        CallError::LostSession => "lost session".into(),
        CallError::Stalled(t) => format!("stalled: {t}"),
        CallError::Failed(t) | CallError::Cut(t) => t.clone(),
        CallError::Unavailable(t) => format!("model not available yet: {t}"),
    }
}

/// Write these drafts of the project and publish each one, written or as it is. Returns how many were published.
pub async fn write_drafts<S: Store>(st: &AppState<S>, project: i64, drafts: Vec<Draft>) -> usize {
    let mut published = 0;
    let (spent, mut left): (Vec<Draft>, Vec<Draft>) =
        drafts.into_iter().partition(|d| d.attempts >= MAX_CALLS);
    if !spent.is_empty() {
        published += publish_as_is(st, project, &spent, "tried twice already").await;
    }
    if left.is_empty() {
        return published;
    }
    let global = st.store.settings(None).await.unwrap_or_default();
    let own = st.store.settings(Some(project)).await.unwrap_or_default();
    let all = settings::effective(&global, &own);
    let (model, effort) = crate::api::lead_brain(&all);
    // The writer is the lead's text call: out of usage, it may move as `usage.when_out` lets the lead.
    let call = crate::outage::gather::Call {
        project,
        role: "lead",
        model: &model,
        tools: false,
    };
    let seat = match crate::outage::gather::plan(st, call).await {
        crate::outage::gather::Plan::Run(seat) => seat,
        crate::outage::gather::Plan::Wait(crate::outage::gather::Held::Limit(_)) => {
            return published
                + publish_as_is(st, project, &left, "the provider's limit is on").await;
        }
        // The plan checks the cap for a call on Claude: a writer that moved off it goes on over the cap.
        crate::outage::gather::Plan::Wait(crate::outage::gather::Held::Cap(over)) => {
            let why = format!("the project is over its cap ({})", over.detail());
            return published + publish_as_is(st, project, &left, &why).await;
        }
    };
    let (model, effort) = (seat.model.clone(), seat.effort(&effort));
    let (provider, _) = crate::providers::run_identity(&model);
    let project_name = crate::db::ProjectStore::project(&st.store, project)
        .await
        .ok()
        .flatten()
        .map(|p| p.name)
        .unwrap_or_default();
    let rules = crate::work::owner_rules(&st.store, project).await;
    let mut why = String::from("the lead's version did not keep to the owner's format");
    loop {
        let calling: Vec<Draft> = left
            .iter()
            .filter(|d| d.attempts < MAX_CALLS)
            .cloned()
            .collect();
        if calling.is_empty() {
            break;
        }
        if let Err(e) = st.store.count_draft_attempt(&calling).await {
            why = format!("the attempt could not be counted: {e}");
            break;
        }
        for d in &mut left {
            if calling.iter().any(|c| c.id == d.id && c.kind == d.kind) {
                d.attempts += 1;
            }
        }
        let mut input = WriteInput {
            project_id: project,
            project_name: project_name.clone(),
            language: language(&all),
            rules: rules.clone(),
            drafts: Vec::new(),
            model: model.clone(),
            effort: effort.clone(),
        };
        for (i, d) in calling.iter().enumerate() {
            input.drafts.push(draft_in(st, i + 1, d).await);
        }
        let started = now_ms();
        match st.lead.write(input).await {
            Ok(out) => {
                st.saw_plan(project, &provider, &out.env.rate, started, true)
                    .await;
                st.record_run(Run {
                    project_id: project,
                    role: "lead".into(),
                    provider: provider.clone(),
                    model: out.env.model.clone(),
                    effort: out.env.effort.clone(),
                    tokens_in: out.env.tokens_in,
                    tokens_out: out.env.tokens_out,
                    tokens_cache: out.env.tokens_cache,
                    cost_usd: out.env.cost_usd,
                    paid_usd: out.env.paid_usd,
                    brief_chars: out.env.context.brief_chars,
                    passed_chars: out.env.context.passed_chars,
                    duration_ms: out.env.duration_ms,
                    ok: true,
                    note: seat.noted(&format!("drafts: {}", calling.len())),
                    started_at: started,
                    ..Run::default()
                })
                .await;
                let mut wrote = 0;
                for (i, d) in calling.iter().enumerate() {
                    let n = (i + 1) as i64;
                    let entry = out.drafts.iter().find(|w| w.n == n).or_else(|| {
                        // One draft, one entry: the number does not matter.
                        (calling.len() == 1 && out.drafts.len() == 1).then(|| &out.drafts[0])
                    });
                    let Some(w) = entry else { continue };
                    if publish_written(st, project, d, w).await {
                        wrote += 1;
                        left.retain(|l| !(l.id == d.id && l.kind == d.kind));
                    }
                }
                published += wrote;
                if wrote > 0 {
                    crate::steps::note(format!("project {project}: Trina wrote {wrote} drafts"));
                }
                if wrote < calling.len() {
                    crate::steps::note(format!(
                        "project {project}: {} drafts did not come back in the owner's format",
                        calling.len() - wrote
                    ));
                }
            }
            Err(CallError::NotInstalled) => {
                why = error_text(&CallError::NotInstalled);
                break;
            }
            Err(e) => {
                let text = error_text(&e);
                let limited = matches!(e, CallError::Limit(_));
                if let CallError::Limit(t) = &e {
                    crate::usage::hit(&st.limits, &provider, t, now_ms());
                    st.emit("usage", project, json!({}));
                }
                st.record_run(Run {
                    project_id: project,
                    role: "lead".into(),
                    provider: provider.clone(),
                    model: model.clone(),
                    ok: false,
                    note: seat.noted(&text).chars().take(300).collect(),
                    started_at: started,
                    ..Run::default()
                })
                .await;
                crate::steps::note(format!("project {project}: writing drafts failed: {text}"));
                why = format!("the lead's call failed: {text}");
                if limited {
                    break;
                }
            }
        }
        if left.is_empty() {
            break;
        }
    }
    if !left.is_empty() {
        published += publish_as_is(st, project, &left, &why).await;
    }
    published
}

/// One draft as the lead gets it, with its task.
async fn draft_in<S: Store>(st: &AppState<S>, n: usize, d: &Draft) -> DraftIn {
    let mut input = DraftIn {
        n,
        kind: d.kind,
        author: d.author.clone(),
        task_title: String::new(),
        task_objective: String::new(),
        task_request: String::new(),
        question: None,
        report: None,
    };
    match d.kind {
        DraftKind::Decision => {
            let q = serde_json::from_str::<DecisionDraft>(&d.draft).ok();
            if let Some(task) = match &q {
                Some(q) => st.store.task(q.task_id).await.ok().flatten(),
                None => None,
            } {
                input.task_title = task.title;
                input.task_objective = task.objective;
                input.task_request = task.request;
            }
            input.question = q;
        }
        DraftKind::Report => input.report = serde_json::from_str(&d.draft).ok(),
    }
    input
}

/// Publish a draft with the lead's version, if it keeps to the owner's format. False leaves it for the retry.
async fn publish_written<S: Store>(st: &AppState<S>, project: i64, d: &Draft, w: &Written) -> bool {
    match d.kind {
        DraftKind::Decision => {
            let Ok(q) = serde_json::from_str::<DecisionDraft>(&d.draft) else {
                return false;
            };
            let Some(fitted) = q.fit(w) else {
                return false;
            };
            match st.store.publish_decision(d.id, Some(&fitted)).await {
                Ok(Some(decision)) => {
                    announce_decision(st, project, &decision, Some(q.task_id), &fitted.topic).await;
                    true
                }
                // Published meanwhile: nothing to announce, nothing to retry.
                Ok(None) => true,
                Err(e) => {
                    crate::steps::note(format!(
                        "project {project}: draft {} not published: {e}",
                        d.id
                    ));
                    false
                }
            }
        }
        DraftKind::Report => {
            let Some(written) = fit_report(w) else {
                return false;
            };
            match st.store.publish_report(d.id, Some(written)).await {
                Ok(Some(doc)) => {
                    announce_report(st, project, &doc).await;
                    true
                }
                Ok(None) => true,
                Err(e) => {
                    crate::steps::note(format!(
                        "project {project}: report {} not published: {e}",
                        d.id
                    ));
                    false
                }
            }
        }
    }
}

/// Publish drafts as the starlings wrote them, marked so. Returns how many could be.
async fn publish_as_is<S: Store>(
    st: &AppState<S>,
    project: i64,
    drafts: &[Draft],
    why: &str,
) -> usize {
    let mut done = 0;
    for d in drafts {
        match d.kind {
            DraftKind::Decision => match st.store.publish_decision(d.id, None).await {
                Ok(Some(decision)) => {
                    let task = serde_json::from_str::<DecisionDraft>(&d.draft)
                        .ok()
                        .map(|q| q.task_id);
                    announce_decision(st, project, &decision, task, "").await;
                    done += 1;
                }
                Ok(None) => done += 1,
                Err(e) => crate::steps::note(format!(
                    "project {project}: draft {} not published: {e}",
                    d.id
                )),
            },
            DraftKind::Report => match st.store.publish_report(d.id, None).await {
                Ok(Some(doc)) => {
                    announce_report(st, project, &doc).await;
                    done += 1;
                }
                Ok(None) => done += 1,
                Err(e) => crate::steps::note(format!(
                    "project {project}: report {} not published: {e}",
                    d.id
                )),
            },
        }
    }
    if done > 0 {
        crate::steps::note(format!(
            "project {project}: published {done} drafts as they are: {why}"
        ));
    }
    done
}

/// The chat's short line about a published question, with a button to it, and the panel told.
async fn announce_decision<S: Store>(
    st: &AppState<S>,
    project: i64,
    d: &Decision,
    task: Option<i64>,
    topic: &str,
) {
    let topic = if topic.trim().is_empty() {
        d.title.trim()
    } else {
        topic.trim()
    };
    // The decision id is part of the fingerprint: a question asked again opens a new decision, and only that one
    // releases the task, so the chat must link to it.
    // A task deleted while its question was a draft: the decision stays for the owner, with no notice to hang on it.
    let task = match task.or_else(|| d.blocks.first().map(|b| b.task_id)) {
        Some(id) => st.store.task(id).await.ok().flatten().map(|t| t.id),
        None => None,
    };
    match task {
        Some(task) => {
            crate::pipeline::task_notice(
                st,
                project,
                task,
                format!("question|{task}|{}|{}|{topic}", d.id, d.asked_by),
                "",
            )
            .await
        }
        None => crate::steps::note(format!(
            "project {project}: decision {} published without a task to announce it on",
            d.id
        )),
    }
    for kind in ["decisions", "projects"] {
        st.emit(kind, project, json!({}));
    }
}

/// The chat's short line about a published report, with a button to it, and the panel told.
async fn announce_report<S: Store>(st: &AppState<S>, project: i64, doc: &Doc) {
    let _ = st
        .store
        .add_message(
            project,
            "lead",
            "notice",
            &format!("report|{}|{}|{}", doc.id, doc.author, doc.title),
        )
        .await;
    for kind in ["docs", "messages"] {
        st.emit(kind, project, json!({}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::store;
    use crate::db::{NewProject, ProjectStore};
    use crate::lead::{Lead, LeadFuture, LeadInput};
    use crate::pipeline::{PipelineStore, Question};
    use crate::work::{DocStore, NewTask, Task, WorkStore};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::sync::Notify;

    type Script = Box<dyn Fn(usize, &WriteInput) -> Result<Vec<Written>, CallError> + Send + Sync>;

    /// A lead whose writing follows a script; with a gate, each call waits for it to open.
    struct Writer {
        script: Script,
        calls: AtomicUsize,
        seen: Mutex<Vec<WriteInput>>,
        gate: Option<Arc<Notify>>,
    }

    impl Writer {
        fn new(script: Script) -> Self {
            Self {
                script,
                calls: AtomicUsize::new(0),
                seen: Mutex::new(Vec::new()),
                gate: None,
            }
        }
    }

    impl Lead for Writer {
        fn answer(&self, _: LeadInput) -> LeadFuture<'_> {
            Box::pin(async { Err(CallError::NotInstalled) })
        }

        fn write(&self, input: WriteInput) -> WriteFuture<'_> {
            Box::pin(async move {
                let n = self.calls.fetch_add(1, Ordering::SeqCst);
                self.seen.lock().unwrap().push(input.clone());
                if let Some(gate) = &self.gate {
                    gate.notified().await;
                }
                let drafts = (self.script)(n, &input)?;
                Ok(WriteOut {
                    drafts,
                    env: Reply {
                        model: "test".into(),
                        ..Default::default()
                    },
                })
            })
        }
    }

    fn option(label: &str, recommended: bool) -> NewOption {
        NewOption {
            label: label.into(),
            summary: format!("{label} in a line"),
            body: format!("<div class=\"card\">{label}</div>"),
            pros: "Simple".into(),
            cons: "Slower; uses more tokens".into(),
            recommended,
            ..Default::default()
        }
    }

    /// The lead's version of draft n, in the owner's format; the second option is the one marked.
    fn written(n: i64) -> Written {
        Written {
            n,
            title: format!("¿Dónde guardamos los datos ({n})?"),
            topic: format!("dónde guardar los datos {n}"),
            summary: "El estornino pregunta dónde guardar los datos.".into(),
            why: "Hace falta para seguir.".into(),
            improves: "Los datos no se pierden.".into(),
            context: "<div class=\"grid\"><div class=\"card\">A</div></div>".into(),
            recommendation: "SQLite aguanta más.".into(),
            body: String::new(),
            options: vec![option("JSON", false), option("SQLite", true)],
        }
    }

    fn asked() -> Question {
        Question::new(
            "Should the data go to SQLite or to a JSON file?",
            Some(NewDecision {
                title: "Storage".into(),
                kind: "technical".into(),
                context: "Two ways to keep it.".into(),
                recommendation: "SQLite".into(),
                options: vec![option("SQLite", true), option("JSON", false)],
                ..Default::default()
            }),
        )
    }

    /// A project with `tasks` tasks, and the state with this lead and gather window.
    async fn setup(
        tag: &str,
        lead: Arc<Writer>,
        gather: Duration,
        tasks: usize,
    ) -> (AppState<Sqlite>, i64, Vec<Task>, std::path::PathBuf) {
        let (db, dir) = store(tag).await;
        let p = db
            .create_project(NewProject {
                name: "Alpha".into(),
                description: String::new(),
                folder: None,
            })
            .await
            .unwrap()
            .id;
        let filed: Vec<NewTask> = (0..tasks)
            .map(|i| NewTask {
                title: format!("Task {i}"),
                objective: format!("Objective {i}"),
                ..Default::default()
            })
            .collect();
        db.file_tasks(p, "Una calculadora", &filed, false)
            .await
            .unwrap();
        let mut ts = db.tasks(p).await.unwrap();
        ts.sort_by_key(|t| t.id);
        let st = AppState::new(db, lead).with_gather(gather);
        (st, p, ts, dir)
    }

    /// The decision once it is published and its notice posted (the notice comes right after).
    async fn published(st: &AppState<Sqlite>, did: i64) -> Decision {
        for _ in 0..500 {
            if let Some(d) = st.store.decision(did).await.unwrap()
                && questions(st, d.project_id)
                    .await
                    .iter()
                    .any(|q| q.contains(&format!("|{did}|")))
            {
                return d;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("decision {did} was never published");
    }

    async fn questions(st: &AppState<Sqlite>, p: i64) -> Vec<String> {
        st.store
            .messages(p)
            .await
            .unwrap()
            .into_iter()
            .filter(|m| m.body.starts_with("question|"))
            .map(|m| m.body)
            .collect()
    }

    async fn pending(st: &AppState<Sqlite>, p: i64) -> i64 {
        st.store
            .project_summaries()
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.project.id == p)
            .map(|s| s.pending_decisions)
            .unwrap()
    }

    #[tokio::test]
    async fn a_starlings_question_stays_hidden_until_trina_has_written_it() {
        let gate = Arc::new(Notify::new());
        let mut lead = Writer::new(Box::new(|_, _| Ok(vec![written(1)])));
        lead.gate = Some(gate.clone());
        let lead = Arc::new(lead);
        let (st, p, tasks, dir) = setup("drafts-hidden", lead.clone(), Duration::ZERO, 1).await;
        let task = &tasks[0];
        let did = st
            .store
            .ask_for_task(task, "starling", &asked())
            .await
            .unwrap();
        let blocked = st.store.task(task.id).await.unwrap().unwrap();
        assert_eq!(
            (blocked.state.as_str(), blocked.blocked_by_decision),
            ("blocked", Some(did))
        );
        spawn_writer(st.clone(), p);
        for _ in 0..500 {
            if lead.calls.load(Ordering::SeqCst) == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(lead.calls.load(Ordering::SeqCst), 1);
        // While Trina writes, the owner sees nothing of it.
        assert!(st.store.decisions(p).await.unwrap().is_empty());
        assert!(st.store.decision(did).await.unwrap().is_none());
        assert_eq!(pending(&st, p).await, 0);
        assert!(questions(&st, p).await.is_empty());
        // The owner cannot act on a draft either.
        assert!(
            st.store.set_comment(did, "x").await.unwrap().is_none(),
            "a draft takes no comment"
        );
        gate.notify_one();
        let d = published(&st, did).await;
        assert_eq!(d.title, "¿Dónde guardamos los datos (1)?");
        assert!(!d.why.is_empty() && !d.improves.is_empty());
        assert_eq!(
            (d.asked_by.as_str(), d.kind.as_str()),
            ("starling", "technical")
        );
        assert!(d.options.len() >= 2);
        assert_eq!(
            d.options[0].label, "SQLite",
            "the recommended option comes first"
        );
        assert_eq!(
            d.options.iter().filter(|o| o.recommended).count(),
            1,
            "only one is recommended"
        );
        assert!(d.options[0].recommended);
        assert_eq!(d.options[1].cons, "Slower", "no obvious cons");
        // The way out: still open and blocking, with options, a recommendation and room to comment.
        assert_eq!(
            (d.state.as_str(), d.weight.as_str()),
            ("pending", "blocking")
        );
        assert!(!d.recommendation.is_empty());
        assert_eq!(d.written_by, "trina");
        assert!(d.draft.contains("Storage"), "the starling's draft is kept");
        assert_eq!(pending(&st, p).await, 1);
        let seen = lead.seen.lock().unwrap()[0].clone();
        assert_eq!(seen.drafts.len(), 1);
        assert_eq!(seen.drafts[0].task_title, "Task 0");
        assert!(
            prompt(&seen)
                .text()
                .contains("Should the data go to SQLite or to a JSON file?")
        );
        assert_eq!(
            questions(&st, p).await,
            vec![format!(
                "question|{}|{did}|starling|dónde guardar los datos 1",
                task.id
            )]
        );
        let still = st.store.task(task.id).await.unwrap().unwrap();
        assert_eq!(
            still.blocked_by_decision,
            Some(did),
            "the task waits on the same decision"
        );
        let chosen = st
            .store
            .choose(did, d.options[0].id, "owner")
            .await
            .unwrap()
            .unwrap();
        let released = st
            .store
            .release_blocked(did, &crate::api::decided_text(&chosen))
            .await
            .unwrap();
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].state, "todo");
        assert!(
            released[0]
                .objective
                .contains("Question: Should the data go to SQLite or to a JSON file?"),
            "the starling gets its own question back: {}",
            released[0].objective
        );
        assert!(released[0].objective.contains("The owner decided: SQLite"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn drafts_raised_close_together_are_written_in_one_call() {
        let lead = Arc::new(Writer::new(Box::new(|_, i| {
            Ok(i.drafts.iter().map(|d| written(d.n as i64)).collect())
        })));
        let (st, p, tasks, dir) = setup(
            "drafts-together",
            lead.clone(),
            Duration::from_millis(150),
            2,
        )
        .await;
        let first = st
            .store
            .ask_for_task(&tasks[0], "starling", &asked())
            .await
            .unwrap();
        spawn_writer(st.clone(), p);
        let second = st
            .store
            .ask_for_task(&tasks[1], "head", &asked())
            .await
            .unwrap();
        spawn_writer(st.clone(), p);
        let (a, b) = (published(&st, first).await, published(&st, second).await);
        assert_eq!(lead.calls.load(Ordering::SeqCst), 1);
        let seen = lead.seen.lock().unwrap()[0].clone();
        assert_eq!(seen.drafts.len(), 2);
        assert_eq!(
            seen.drafts
                .iter()
                .map(|d| d.author.as_str())
                .collect::<Vec<_>>(),
            ["starling", "head"]
        );
        assert_eq!(
            (a.written_by.as_str(), b.written_by.as_str()),
            ("trina", "trina")
        );
        assert_eq!(b.asked_by, "head");
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(questions(&st, p).await.len(), 2);
        assert_eq!(lead.calls.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_failing_call_is_retried_once_then_the_draft_is_published_as_it_is() {
        let lead = Arc::new(Writer::new(Box::new(|_, _| {
            Err(CallError::Failed("boom".into()))
        })));
        let (st, p, tasks, dir) = setup("drafts-failing", lead.clone(), Duration::ZERO, 1).await;
        let did = st
            .store
            .ask_for_task(&tasks[0], "starling", &asked())
            .await
            .unwrap();
        spawn_writer(st.clone(), p);
        let d = published(&st, did).await;
        assert_eq!(lead.calls.load(Ordering::SeqCst), 2);
        assert_eq!(d.written_by, "draft");
        assert_eq!(d.title, "Storage", "the starling's own words");
        assert_eq!(
            questions(&st, p).await,
            vec![format!("question|{}|{did}|starling|Storage", tasks[0].id)]
        );
        let runs = st.store.usage_points(p, None, None).await.unwrap();
        assert_eq!(runs.len(), 2, "both failed calls are on record");
        // Nothing loops: no draft is left, so no call and no second notice.
        let left = st.store.pending_drafts(p).await.unwrap();
        assert!(left.is_empty());
        assert_eq!(write_drafts(&st, p, left).await, 0);
        spawn_writer(st.clone(), p);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(lead.calls.load(Ordering::SeqCst), 2);
        assert_eq!(questions(&st, p).await.len(), 1);
        let task = st.store.task(tasks[0].id).await.unwrap().unwrap();
        assert_eq!(task.blocked_by_decision, Some(did));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_call_that_fails_once_is_written_on_the_retry() {
        let lead = Arc::new(Writer::new(Box::new(|n, _| {
            if n == 0 {
                Err(CallError::Stalled("no output".into()))
            } else {
                Ok(vec![written(1)])
            }
        })));
        let (st, p, tasks, dir) = setup("drafts-retry", lead.clone(), Duration::ZERO, 1).await;
        let did = st
            .store
            .ask_for_task(&tasks[0], "head_review", &asked())
            .await
            .unwrap();
        spawn_writer(st.clone(), p);
        let d = published(&st, did).await;
        assert_eq!(lead.calls.load(Ordering::SeqCst), 2);
        assert_eq!(d.written_by, "trina");
        assert_eq!(questions(&st, p).await.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A song as Silbo proposes it, with the characters HTML must escape.
    const SONG: &str = "Run the specs & read what they print:\n  <ok> or \"fail\".";

    /// The song as the lead quotes it in HTML.
    const SONG_HTML: &str =
        "<pre>Run the specs &amp; read what they print:\n  &lt;ok&gt; or &quot;fail&quot;.</pre>";

    #[test]
    fn a_text_is_quoted_whole_as_plain_words_or_as_html_and_a_cut_or_changed_one_is_not() {
        assert!(quotes(&format!("The song:\n{SONG}\nThat is all."), SONG));
        assert!(quotes(
            &format!("<div class=\"card\">{SONG_HTML}</div>"),
            SONG
        ));
        // Only the spacing may differ.
        assert!(quotes(
            "<pre>Run  the specs &amp; read what they print: &lt;ok&gt; or &quot;fail&quot;.</pre>",
            SONG
        ));
        assert!(quotes(
            "<b>Run</b> the specs &amp; read what they print: &lt;ok&gt; or \"fail\".",
            SONG
        ));
        // Cut, reworded or summed up: not the text the owner would approve.
        assert!(!quotes(
            "<pre>Run the specs &amp; read what they print:</pre>",
            SONG
        ));
        assert!(!quotes(
            "<pre>Run the tests &amp; read what they print: &lt;ok&gt; or &quot;fail&quot;.</pre>",
            SONG
        ));
        assert!(!quotes("<p>Silbo asks to run the specs.</p>", SONG));
        assert!(quotes("<p>Anything</p>", ""));
    }

    /// A proposed song's draft: an ordinary question whose context must quote `verbatim`.
    fn song_draft(verbatim: &str) -> DecisionDraft {
        DecisionDraft {
            task_id: 1,
            decision: asked().ask,
            verbatim: verbatim.into(),
            ..Default::default()
        }
    }

    #[test]
    fn the_leads_version_of_a_proposed_song_is_kept_only_when_it_quotes_the_song_word_for_word() {
        let mut w = written(1);
        assert!(song_draft("").fit(&w).is_some(), "nothing to quote");
        assert!(song_draft(SONG).fit(&w).is_none(), "the song is missing");
        w.context =
            "<div class=\"card\"><pre>Run the specs before saying it is done.</pre></div>".into();
        assert!(song_draft(SONG).fit(&w).is_none(), "the lead's own words");
        w.context = format!("<div class=\"card\">{SONG_HTML}</div>");
        let fitted = song_draft(SONG).fit(&w).expect("the song quoted whole");
        assert!(fitted.decision.context.contains(SONG_HTML));
    }

    #[tokio::test]
    async fn a_proposed_song_the_lead_did_not_quote_is_written_again_with_the_song_in_the_prompt() {
        let lead = Arc::new(Writer::new(Box::new(|n, _| {
            let mut w = written(1);
            if n > 0 {
                w.context = format!("<div class=\"card\">{SONG_HTML}</div>");
            }
            Ok(vec![w])
        })));
        let (st, p, tasks, dir) = setup("drafts-verbatim", lead.clone(), Duration::ZERO, 1).await;
        let did = st
            .store
            .ask_for_task(&tasks[0], "starling", &asked())
            .await
            .unwrap();
        let draft = DecisionDraft {
            task_id: tasks[0].id,
            ..song_draft(SONG)
        };
        sqlx::query("UPDATE decisions SET draft = ? WHERE id = ?")
            .bind(serde_json::to_string(&draft).unwrap())
            .bind(did)
            .execute(&st.store.pool)
            .await
            .unwrap();
        spawn_writer(st.clone(), p);
        let d = published(&st, did).await;
        assert_eq!(lead.calls.load(Ordering::SeqCst), 2);
        assert_eq!(d.written_by, "trina");
        assert!(d.context.contains(SONG_HTML), "{}", d.context);
        let seen = lead.seen.lock().unwrap()[0].clone();
        let text = prompt(&seen).text().to_owned();
        assert!(
            text.contains(&format!(
                "The text to quote word for word in the context:\n{SONG}\n"
            )),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The integrator's question about kept work, as its draft says it.
    fn kept_draft() -> NewDecision {
        crate::integrate::kept_decision(
            &crate::work::Task {
                id: 1,
                title: "Calc".into(),
                ..Default::default()
            },
            "kept/1-calc",
            "a.txt",
        )
    }

    #[test]
    fn what_a_kept_work_option_does_follows_the_number_it_says_not_its_label_or_place() {
        let draft = kept_draft();
        assert_eq!(draft.asked_by, "integrator");
        // The lead words them in Spanish and swaps them: the second option of the draft is first now.
        let mut w = written(1);
        let mut discard = option("Descartar el trabajo", false);
        discard.of = 2;
        let mut keep = option("Guardar la rama", true);
        keep.of = 1;
        w.options = vec![keep.clone(), discard.clone()];
        let f = fit_decision(&draft, &w).unwrap();
        assert_eq!(
            f.decision
                .options
                .iter()
                .map(|o| (o.label.as_str(), o.effect.as_str()))
                .collect::<Vec<_>>(),
            [
                ("Guardar la rama", "keep_work"),
                ("Descartar el trabajo", "drop_work")
            ]
        );
        // The recommended one may come second in the draft and still be first in the lead's version.
        discard.recommended = true;
        keep.recommended = false;
        w.options = vec![keep.clone(), discard.clone()];
        let f = fit_decision(&draft, &w).unwrap();
        assert_eq!(
            (
                f.decision.options[0].label.as_str(),
                f.decision.options[0].effect.as_str()
            ),
            ("Descartar el trabajo", "drop_work")
        );
        // An option that does not say which it is, or says one twice or one that is not there, sends it back.
        keep.of = 0;
        w.options = vec![keep.clone(), discard.clone()];
        assert!(fit_decision(&draft, &w).is_none());
        keep.of = 2;
        w.options = vec![keep.clone(), discard.clone()];
        assert!(fit_decision(&draft, &w).is_none());
        keep.of = 3;
        w.options = vec![keep.clone(), discard.clone()];
        assert!(fit_decision(&draft, &w).is_none());
        // Dropping one of the two choices would hide it from the owner.
        keep.of = 1;
        w.options = vec![keep, discard];
        w.options.truncate(1);
        assert!(fit_decision(&draft, &w).is_none());
        // Other askers' questions have no effects.
        let f = fit_decision(&asked().ask, &written(1)).unwrap();
        assert!(f.decision.options.iter().all(|o| o.effect.is_empty()));
    }

    #[tokio::test]
    async fn the_leads_version_of_the_kept_work_question_keeps_what_each_option_does() {
        let lead = Arc::new(Writer::new(Box::new(|_, _| {
            let mut w = written(1);
            let mut discard = option("Descartar el trabajo", false);
            discard.of = 2;
            let mut keep = option("Guardar la rama", true);
            keep.of = 1;
            w.options = vec![discard, keep];
            Ok(vec![w])
        })));
        let (st, p, tasks, dir) = setup("drafts-kept", lead.clone(), Duration::ZERO, 1).await;
        let did = st
            .store
            .add_kept_decision(&tasks[0], kept_draft())
            .await
            .unwrap();
        let drafts = st.store.pending_drafts(p).await.unwrap();
        assert_eq!(write_drafts(&st, p, drafts).await, 1);
        let d = published(&st, did).await;
        assert_eq!(d.written_by, "trina");
        let by_label: Vec<(&str, &str)> = d
            .options
            .iter()
            .map(|o| (o.label.as_str(), o.effect.as_str()))
            .collect();
        assert!(
            by_label.contains(&("Guardar la rama", "keep_work"))
                && by_label.contains(&("Descartar el trabajo", "drop_work")),
            "{by_label:?}"
        );
        assert_eq!(st.store.kept_task_of(did).await.unwrap(), Some(tasks[0].id));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_draft_tried_twice_before_a_restart_is_published_without_another_call() {
        let lead = Arc::new(Writer::new(Box::new(|_, _| Ok(vec![written(1)]))));
        let (st, p, tasks, dir) = setup("drafts-restart", lead.clone(), Duration::ZERO, 1).await;
        let did = st
            .store
            .ask_for_task(&tasks[0], "starling", &asked())
            .await
            .unwrap();
        sqlx::query("UPDATE decisions SET write_attempts = 2 WHERE id = ?")
            .bind(did)
            .execute(&st.store.pool)
            .await
            .unwrap();
        assert_eq!(st.store.draft_projects().await.unwrap(), vec![p]);
        let drafts = st.store.pending_drafts(p).await.unwrap();
        assert_eq!(drafts[0].attempts, 2);
        assert_eq!(write_drafts(&st, p, drafts).await, 1);
        assert_eq!(lead.calls.load(Ordering::SeqCst), 0);
        let d = published(&st, did).await;
        assert_eq!(d.written_by, "draft");
        assert_eq!(questions(&st, p).await.len(), 1);
        assert!(st.store.draft_projects().await.unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn with_the_providers_limit_on_drafts_are_published_without_a_call() {
        let lead = Arc::new(Writer::new(Box::new(|_, _| Ok(vec![written(1)]))));
        let (st, p, tasks, dir) = setup("drafts-limit", lead.clone(), Duration::ZERO, 1).await;
        let did = st
            .store
            .ask_for_task(&tasks[0], "starling", &asked())
            .await
            .unwrap();
        crate::usage::hit(&st.limits, "claude", "usage limit reached", now_ms());
        let drafts = st.store.pending_drafts(p).await.unwrap();
        assert_eq!(write_drafts(&st, p, drafts).await, 1);
        assert_eq!(lead.calls.load(Ordering::SeqCst), 0);
        assert_eq!(published(&st, did).await.written_by, "draft");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_local_writer_is_not_held_by_claudes_limit_nor_lifts_it() {
        let lead = Arc::new(Writer::new(Box::new(|_, _| Ok(vec![written(1)]))));
        let (st, p, tasks, dir) = setup("drafts-local", lead.clone(), Duration::ZERO, 1).await;
        st.store
            .set_setting(
                Some(p),
                "lead.model",
                Some(&serde_json::json!("ollama:qwen3.8:27b")),
            )
            .await
            .unwrap();
        let did = st
            .store
            .ask_for_task(&tasks[0], "starling", &asked())
            .await
            .unwrap();
        let limit = crate::usage::claude_limit(now_ms(), true);
        st.limits.lock().unwrap().insert("claude".into(), limit);
        let drafts = st.store.pending_drafts(p).await.unwrap();
        assert_eq!(write_drafts(&st, p, drafts).await, 1);
        assert_eq!(lead.calls.load(Ordering::SeqCst), 1);
        assert_eq!(published(&st, did).await.written_by, "trina");
        assert!(crate::usage::active(&st.limits, "claude", now_ms()).is_some());
        let detected: i64 =
            sqlx::query_scalar("SELECT count(*) FROM usage_events WHERE source = 'detected'")
                .fetch_one(&st.store.pool)
                .await
                .unwrap();
        assert_eq!(detected, 0);
        let provider: String =
            sqlx::query_scalar("SELECT provider FROM runs WHERE project_id = ? AND role = 'lead'")
                .bind(p)
                .fetch_one(&st.store.pool)
                .await
                .unwrap();
        assert_eq!(provider, "ollama");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_version_out_of_the_owners_format_is_retried_then_the_draft_is_published() {
        let lead = Arc::new(Writer::new(Box::new(|n, _| {
            let mut w = written(1);
            if n == 0 {
                w.why = String::new();
                w.options.truncate(1);
            } else {
                w.context = "<script>alert(1)</script>".into();
            }
            Ok(vec![w])
        })));
        let (st, p, tasks, dir) = setup("drafts-format", lead.clone(), Duration::ZERO, 1).await;
        let did = st
            .store
            .ask_for_task(&tasks[0], "visto", &asked())
            .await
            .unwrap();
        spawn_writer(st.clone(), p);
        let d = published(&st, did).await;
        assert_eq!(lead.calls.load(Ordering::SeqCst), 2);
        assert_eq!(d.written_by, "draft");
        assert!(!d.context.contains("<script"));
        assert_eq!(
            questions(&st, p).await,
            vec![format!("question|{}|{did}|visto|Storage", tasks[0].id)]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_lead_s_version_keeps_the_owners_format() {
        let draft = asked().decision(
            &Task {
                title: "Calc".into(),
                ..Default::default()
            },
            "head",
        );
        let draft = NewDecision {
            kind: "product".into(),
            ..draft
        };
        let f = fit_decision(&draft, &written(1)).unwrap();
        assert_eq!(f.decision.options[0].label, "SQLite");
        assert!(f.decision.options[0].recommended && !f.decision.options[1].recommended);
        assert_eq!(f.decision.options[0].cons, "Slower");
        assert_eq!(
            (
                f.decision.kind.as_str(),
                f.decision.asked_by.as_str(),
                f.decision.group.as_str()
            ),
            ("product", "head", "Calc"),
            "who asks, the kind and the group stay the draft's"
        );
        assert_eq!((f.decision.iterates, f.decision.decided), (None, None));
        assert_eq!(f.topic, "dónde guardar los datos 1");
        // Several marked: the first one wins.
        let mut w = written(1);
        w.options = vec![option("A", false), option("B", true), option("C", true)];
        let f = fit_decision(&draft, &w).unwrap();
        assert_eq!(
            f.decision
                .options
                .iter()
                .map(|o| (o.label.as_str(), o.recommended))
                .collect::<Vec<_>>(),
            [("B", true), ("A", false), ("C", false)]
        );
        // More than four are cut to four.
        w.options = (0..6).map(|i| option(&format!("O{i}"), i == 0)).collect();
        assert_eq!(fit_decision(&draft, &w).unwrap().decision.options.len(), 4);
        // What does not keep to the format.
        for broken in [
            Written {
                title: " ".into(),
                ..written(1)
            },
            Written {
                summary: String::new(),
                ..written(1)
            },
            Written {
                why: String::new(),
                ..written(1)
            },
            Written {
                improves: String::new(),
                ..written(1)
            },
            Written {
                recommendation: String::new(),
                ..written(1)
            },
            Written {
                options: vec![option("Only", true)],
                ..written(1)
            },
            Written {
                options: vec![option("A", false), option("B", false)],
                ..written(1)
            },
            Written {
                context: "<img src=\"https://x.test/a.png\">".into(),
                ..written(1)
            },
            Written {
                options: vec![
                    option("A", true),
                    NewOption {
                        body: "<b onclick=\"x()\">B</b>".into(),
                        ..option("B", false)
                    },
                ],
                ..written(1)
            },
        ] {
            assert!(fit_decision(&draft, &broken).is_none(), "{broken:?}");
        }
        // A question answered in words stays one.
        let free = NewDecision {
            options: vec![],
            ..draft.clone()
        };
        let w = Written {
            options: vec![],
            recommendation: String::new(),
            ..written(1)
        };
        assert!(fit_decision(&free, &w).unwrap().decision.options.is_empty());
        assert!(
            fit_decision(&draft, &w).is_none(),
            "a question with options keeps them"
        );
    }

    #[test]
    fn rich_html_is_allowed_but_nothing_that_runs_or_loads_from_outside() {
        for ok in [
            "Plain words, on time = fine.",
            "<div class=\"grid\"><div class=\"card recommended\"><span class=\"pill ok\">ok</span></div></div>",
            "<div class=\"flow\"><span>A</span><span class=\"arrow\">→</span><span>B</span></div>",
            "<table><tr><th>A</th></tr></table><div class=\"callout warn\">Ojo</div>",
            "<svg viewBox=\"0 0 10 10\"><rect width=\"5\" height=\"5\"/></svg>",
            "<img src=\"data:image/png;base64,AAAA\">",
            "<a href=\"https://example.com\">more</a>",
        ] {
            assert!(clean_html(ok), "{ok}");
        }
        for bad in [
            "<SCRIPT>x</SCRIPT>",
            "<iframe src=\"a\">",
            "<object>",
            "<embed>",
            "<link rel=\"stylesheet\" href=\"a.css\">",
            "<meta http-equiv=\"refresh\">",
            "<base href=\"/\">",
            "<div onclick=\"x()\">",
            "<svg><rect onLoad = \"x()\"/></svg>",
            "<a href=\"javascript:x()\">",
            "<img src=\"https://x.test/a.png\">",
            "<img src = '//x.test/a.png'>",
            "<img srcset=\"http://x.test/a.png 2x\">",
            "<div style=\"background: url( 'https://x.test/a.png')\">",
            "<style>@import 'x.css';</style>",
        ] {
            assert!(!clean_html(bad), "{bad}");
        }
    }

    #[test]
    fn obvious_cons_are_dropped() {
        assert_eq!(
            plain_cons("Más lento; Gasta más uso; uses more tokens;  Hard to undo ; More usage"),
            "Más lento; Hard to undo"
        );
        assert_eq!(plain_cons(""), "");
    }

    #[test]
    fn the_prompt_names_the_owners_language_rules_and_each_draft() {
        let input = WriteInput {
            project_name: "Alpha".into(),
            language: "Spanish".into(),
            rules: vec!["Plain words".into()],
            drafts: vec![
                DraftIn {
                    n: 1,
                    kind: DraftKind::Decision,
                    author: "head".into(),
                    task_title: "Calc".into(),
                    task_objective: "Compute tips".into(),
                    task_request: "Quiero propinas".into(),
                    question: Some(DecisionDraft {
                        task_id: 1,
                        text: "Which rounding?".into(),
                        decision: NewDecision {
                            title: "Rounding".into(),
                            ..Default::default()
                        },
                        ruling: false,
                        refusal: false,
                        ..Default::default()
                    }),
                    report: None,
                },
                DraftIn {
                    n: 2,
                    kind: DraftKind::Report,
                    author: "head_review".into(),
                    task_title: String::new(),
                    task_objective: String::new(),
                    task_request: String::new(),
                    question: None,
                    report: Some(ReportDraft {
                        title: "Night".into(),
                        body: "All green".into(),
                    }),
                },
            ],
            ..Default::default()
        };
        let p = prompt(&input).text().to_owned();
        for part in [
            "Spanish",
            "Plain words",
            "Draft 1: a question",
            "Raised by: head",
            "Quiero propinas",
            "Which rounding?",
            "\"Rounding\"",
            "Draft 2: a report",
            "All green",
        ] {
            assert!(p.contains(part), "{part} in {p}");
        }
        let system = prompt(&WriteInput::default()).text().to_owned();
        assert!(system.contains("the language of the owner's own words"));
        // The schema asks for every field, and parsing is lenient.
        let s = schema();
        assert_eq!(
            s["properties"]["drafts"]["items"]["required"]
                .as_array()
                .unwrap()
                .len(),
            10
        );
        let got = parse(&json!({"drafts": [
            {"n": 2, "title": "T", "options": [{"label": "A"}, {"summary": "no label"}]},
            "nonsense"
        ]}));
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].n, got[0].options.len()), (2, 1));
        assert!(parse(&Value::Null).is_empty());
    }

    #[tokio::test]
    async fn a_starlings_report_is_hidden_until_it_is_written_and_announced_once() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let gate = Arc::new(Notify::new());
        let mut lead = Writer::new(Box::new(|_, _| {
            Ok(vec![Written {
                n: 1,
                title: "Informe de la noche".into(),
                topic: "la noche".into(),
                body: "<div class=\"callout ok\">Todo en verde</div>".into(),
                ..Default::default()
            }])
        }));
        lead.gate = Some(gate.clone());
        let lead = Arc::new(lead);
        let (st, p, _, dir) = setup("drafts-report", lead.clone(), Duration::ZERO, 0).await;
        let app = crate::api::router(st.clone());
        let req = Request::builder()
            .method("POST")
            .uri(format!("/api/projects/{p}/docs"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"kind": "report", "title": "Overnight", "body": "all green", "author": "starling"})
                    .to_string(),
            ))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        let doc: Value =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        let id = doc["id"].as_i64().unwrap();
        for _ in 0..500 {
            if lead.calls.load(Ordering::SeqCst) == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            st.store.docs(p).await.unwrap().is_empty(),
            "hidden while written"
        );
        let notices = || async {
            st.store
                .messages(p)
                .await
                .unwrap()
                .into_iter()
                .filter(|m| m.kind == "notice")
                .map(|m| m.body)
                .collect::<Vec<_>>()
        };
        assert!(notices().await.is_empty(), "not announced yet");
        gate.notify_one();
        for _ in 0..500 {
            if !notices().await.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let docs = st.store.docs(p).await.unwrap();
        assert_eq!(docs.len(), 1);
        assert_eq!(
            (
                docs[0].title.as_str(),
                docs[0].written_by.as_str(),
                docs[0].author.as_str()
            ),
            ("Informe de la noche", "trina", "starling")
        );
        assert!(docs[0].draft.contains("Overnight"));
        assert_eq!(
            notices().await,
            vec![format!("report|{id}|starling|Informe de la noche")]
        );
        let seen = lead.seen.lock().unwrap()[0].clone();
        assert_eq!(seen.drafts[0].kind, DraftKind::Report);
        let _ = std::fs::remove_dir_all(dir);
    }
}
