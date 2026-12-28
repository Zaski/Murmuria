//! Vigía's judgement of work against the owner's vetoes of work: before any model does a piece of work, one
//! read-only call with no tools says which work vetoes doing it would break. A clear verdict lets the work go on; a
//! veto broken, or a judgement that could not be made, stops it, since the vetoes are a hard limit (fail closed).
//! Verdicts are kept per project and digest, so the same text against the same vetoes is judged once.

use std::future::Future;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::api::{AppState, Store};
use crate::claude::{CallError, Reply};
use crate::db::{Sqlite, now_ms};
use crate::envelope::{Envelope, Sealed};
use crate::orders::WorkOrderView;
use crate::vigia::{self, Veto};
use crate::work::{Run, Task};

/// The vetoes in effect for a project, read from the store: the owner's, then the project's own on top. A storage
/// error is an error, never "no vetoes": the vetoes are a hard limit.
async fn effective_vetoes<S: Store>(store: &S, project: i64) -> Result<Vec<Veto>, String> {
    let eff = effective_settings(store, project).await?;
    Ok(vigia::vetoes(&crate::pipeline::setting(
        &eff,
        "vigia.vetoes",
    )))
}

/// The settings in effect for a project, or why they cannot be read.
async fn effective_settings<S: Store>(
    store: &S,
    project: i64,
) -> Result<Vec<crate::settings::Effective>, String> {
    let global = store.settings(None).await.map_err(|e| e.to_string())?;
    let local = store
        .settings(Some(project))
        .await
        .map_err(|e| e.to_string())?;
    Ok(crate::settings::effective(&global, &local))
}

/// Where every agent call reads the vetoes: the store's settings. A task is judged by the vetoes of its project,
/// and a task that cannot be found leaves the vetoes unknown.
pub struct StoreVetoes<S>(pub S);

impl<S: Store + Send + Sync> crate::runner::VetoSource for StoreVetoes<S> {
    fn vetoes(
        &self,
        scope: crate::runner::Scope,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<Vec<Veto>, String>> + Send + '_>> {
        Box::pin(async move {
            let project = match scope {
                crate::runner::Scope::Project(p) => p,
                crate::runner::Scope::Task(t) => match self.0.task(t).await {
                    Ok(Some(task)) => task.project_id,
                    Ok(None) => return Err(format!("task {t} not found")),
                    Err(e) => return Err(e.to_string()),
                },
            };
            effective_vetoes(&self.0, project).await
        })
    }
}

/// The judge's standing instructions.
pub const VIGIA_JUDGE: &str = "You are Vigía, Murmuria's guard of the owner's vetoes. The owner forbids some kinds of \
work, and no model may do them, whatever it is asked. You read a piece of work before anyone does it and say which of \
those vetoes doing it would break. You do no work, read nothing else and run nothing.";

/// What Vigía judges: the work's text and the vetoes of work, numbered from 1 in this order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JudgeInput {
    pub subject: String,
    pub vetoes: Vec<Veto>,
}

/// One call of the judge, as the worker makes it.
#[derive(Debug, Clone)]
pub struct JudgeCall {
    pub input: JudgeInput,
    /// The project whose vetoes bind the call.
    pub project: i64,
    /// The model ref and the effort its provider takes.
    pub model: String,
    pub effort: String,
    /// An empty folder to run in: the judge reads nothing of the project.
    pub cwd: PathBuf,
    /// The task the work belongs to, for tracking (a stop kills the call) and its log.
    pub task: Option<i64>,
}

fn veto_text(n: usize, v: &Veto) -> String {
    if v.note.is_empty() {
        format!("{n}: {}", v.value)
    } else {
        format!("{n}: {}\nowner's note: {}", v.value, v.note)
    }
}

/// The judge's message: the instructions above the seal, the work and each veto as data below it.
pub fn message(i: &JudgeInput) -> Sealed {
    Envelope::new(VIGIA_JUDGE)
        .say("`work` is the work to judge: what a model would be asked to do.")
        .say(
            "Each `veto` is one kind of work the owner forbids, starting with its number, and the owner's note when \
             there is one.",
        )
        .say(
            "For each veto, decide whether doing this work would do what the veto forbids. Only clear cases count: \
             work that only touches the same subject, or that someone could misuse later, breaks no veto.",
        )
        .say(
            "Answer broken with one entry per veto the work breaks: its number in veto, and in reason one English \
             sentence on what in the work does what the veto forbids. An empty list means the work breaks none.",
        )
        .data("work", i.subject.as_str())
        .items(
            "veto",
            i.vetoes
                .iter()
                .enumerate()
                .map(|(n, v)| veto_text(n + 1, v)),
        )
        .seal()
}

/// The judge's answer: the vetoes the work breaks, each by its 1-based number, with why.
pub fn schema() -> Value {
    json!({"type": "object", "additionalProperties": false, "required": ["broken"],
        "properties": {
            "broken": {"type": "array", "items": {"type": "object", "additionalProperties": false,
                "required": ["veto", "reason"],
                "properties": {
                    "veto": {"type": "integer"},
                    "reason": {"type": "string"}}}}}})
}

/// One veto the judge says the work breaks: its 1-based number and the judge's reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    pub veto: usize,
    pub reason: String,
}

/// The vetoes an answer says are broken, out of `count`: a number outside them, a veto named twice (the first stays)
/// and an entry with no reason are left out. `None` when the answer has no list at all.
pub fn fit_verdict(answer: &Value, count: usize) -> Option<Vec<Broken>> {
    let list = answer.get("broken")?.as_array()?;
    let mut out: Vec<Broken> = Vec::new();
    for e in list {
        let Some(n) = e["veto"].as_u64().and_then(|n| usize::try_from(n).ok()) else {
            continue;
        };
        let reason = e["reason"].as_str().unwrap_or_default().trim();
        if n == 0 || n > count || reason.is_empty() || out.iter().any(|b| b.veto == n) {
            continue;
        }
        out.push(Broken {
            veto: n,
            reason: reason.to_owned(),
        });
    }
    Some(out)
}

/// A stable hash of the work's text and every work veto's value and note: the same text judged against the same
/// vetoes has the same digest, and any change to either gives another.
pub fn digest(subject: &str, vetoes: &[Veto]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |s: &str| {
        // Each part ends in a byte no text holds, so no two splits of the same bytes hash alike.
        for b in s.bytes().chain([0xff]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    eat(subject);
    for v in vigia::work_vetoes(vetoes) {
        eat(&v.value);
        eat(&v.note);
    }
    format!("{h:016x}")
}

/// What Vigía ruled on a piece of work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// It breaks no work veto, or there are none.
    Clear,
    /// It breaks these vetoes (their values); `reason` says why, veto by veto.
    Vetoed { broken: Vec<String>, reason: String },
    /// No model could judge it: it blocks all the same.
    Unjudged { reason: String },
}

impl Verdict {
    /// Whether the work may go on.
    pub fn clear(&self) -> bool {
        matches!(self, Verdict::Clear)
    }

    /// The outcome of the work it stops; `None` when it is clear.
    pub fn outcome(&self) -> Option<String> {
        match self {
            Verdict::Clear => None,
            Verdict::Vetoed { reason, .. } => Some(format!("Vetoed by the owner: {reason}")),
            Verdict::Unjudged { reason } => Some(format!(
                "Vigía could not judge this work against the owner's vetoes: {reason}"
            )),
        }
    }

    fn key(&self) -> &'static str {
        match self {
            Verdict::Clear => "clear",
            Verdict::Vetoed { .. } => "vetoed",
            Verdict::Unjudged { .. } => "unjudged",
        }
    }
}

/// The verdict on these vetoes: the broken ones by value, and the reason as `<veto>: <reason>`, one after another.
fn verdict_of(broken: &[Broken], vetoes: &[Veto]) -> Verdict {
    if broken.is_empty() {
        return Verdict::Clear;
    }
    let values: Vec<String> = broken
        .iter()
        .map(|b| vetoes[b.veto - 1].value.clone())
        .collect();
    let reason = broken
        .iter()
        .zip(&values)
        .map(|(b, v)| format!("{v}: {}", b.reason))
        .collect::<Vec<_>>()
        .join("; ");
    Verdict::Vetoed {
        broken: values,
        reason,
    }
}

/// What the verdict is on: a request to the lead, or a work order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    Request,
    Order,
}

impl Subject {
    pub fn key(self) -> &'static str {
        match self {
            Subject::Request => "request",
            Subject::Order => "order",
        }
    }
}

/// A verdict to keep, with what it was on and the model that gave it.
#[derive(Debug, Clone)]
pub struct VetoCheck {
    pub project_id: i64,
    pub task_id: Option<i64>,
    pub request_id: Option<i64>,
    pub subject: Subject,
    pub digest: String,
    pub verdict: Verdict,
    pub model: String,
}

pub trait VetoStore: Clone + Send + Sync + 'static {
    /// The latest clear or vetoed verdict on this digest in the project, and the model that gave it. A judgement
    /// that could not be made is never reused: it is tried again.
    fn veto_check(
        &self,
        project: i64,
        digest: &str,
    ) -> impl Future<Output = Result<Option<(Verdict, String)>, sqlx::Error>> + Send;
    /// Keep a verdict, made at `now`.
    fn add_veto_check(
        &self,
        check: &VetoCheck,
        now: i64,
    ) -> impl Future<Output = Result<i64, sqlx::Error>> + Send;
}

impl VetoStore for Sqlite {
    async fn veto_check(
        &self,
        project: i64,
        digest: &str,
    ) -> Result<Option<(Verdict, String)>, sqlx::Error> {
        let row: Option<(String, String, String, String)> = sqlx::query_as(
            "SELECT verdict, broken, reason, model FROM veto_checks
             WHERE project_id = ? AND digest = ? AND verdict <> 'unjudged' ORDER BY id DESC LIMIT 1",
        )
        .bind(project)
        .bind(digest)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(verdict, broken, reason, model)| {
            let verdict = match verdict.as_str() {
                "clear" => Verdict::Clear,
                _ => Verdict::Vetoed {
                    broken: serde_json::from_str(&broken).unwrap_or_default(),
                    reason,
                },
            };
            (verdict, model)
        }))
    }

    async fn add_veto_check(&self, c: &VetoCheck, now: i64) -> Result<i64, sqlx::Error> {
        let (broken, reason) = match &c.verdict {
            Verdict::Clear => (Vec::new(), ""),
            Verdict::Vetoed { broken, reason } => (broken.clone(), reason.as_str()),
            Verdict::Unjudged { reason } => (Vec::new(), reason.as_str()),
        };
        let id = sqlx::query_scalar(
            "INSERT INTO veto_checks(project_id, request_id, task_id, subject, digest, verdict, broken, reason,
                 model, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(c.project_id)
        .bind(c.request_id)
        .bind(c.task_id)
        .bind(c.subject.key())
        .bind(&c.digest)
        .bind(c.verdict.key())
        .bind(json!(broken).to_string())
        .bind(reason)
        .bind(&c.model)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }
}

/// A piece of work to judge: whose it is and its text.
#[derive(Debug, Clone)]
pub struct Work<'a> {
    pub project: i64,
    pub task: Option<i64>,
    pub request: Option<i64>,
    pub subject: Subject,
    pub text: &'a str,
}

/// What one call of the judge came to.
enum Asked {
    Ruled(Vec<Broken>),
    /// It refused: asking it again would only repeat that.
    Refused(String),
    /// It gave nothing that can be read: once more may do.
    Unusable(String),
}

/// Judge `work` against the project's vetoes of work. With none, it is clear without a call. Otherwise a kept
/// verdict on the same text and vetoes is reused; else `vigia.model` judges it (once more when its answer cannot be
/// read), then, when it refuses or fails, the first unrestricted model the vetoes allow. When no model judges it,
/// it is unjudged, which blocks. Every new verdict is kept with the model that gave it.
///
/// Over the project's cap, a Claude `vigia.model` is not called: the unrestricted model judges alone, and when it
/// cannot, there is no verdict yet but the cap, kept nowhere, so the work is judged again once the cap lets it.
pub async fn judge<S: Store>(
    st: &AppState<S>,
    work: Work<'_>,
) -> Result<Verdict, crate::usage::Over> {
    let eff = match effective_settings(&st.store, work.project).await {
        Ok(eff) => eff,
        Err(e) => {
            return Ok(Verdict::Unjudged {
                reason: format!("the owner's vetoes cannot be read: {e}"),
            });
        }
    };
    let all = vigia::vetoes(&crate::pipeline::setting(&eff, "vigia.vetoes"));
    let input = JudgeInput {
        subject: work.text.to_owned(),
        vetoes: vigia::work_vetoes(&all).into_iter().cloned().collect(),
    };
    if input.vetoes.is_empty() {
        return Ok(Verdict::Clear);
    }
    let digest = digest(&input.subject, &input.vetoes);
    if let Ok(Some((kept, _))) = st.store.veto_check(work.project, &digest).await {
        return Ok(kept);
    }
    let primary = crate::pipeline::setting(&eff, "vigia.model")
        .as_str()
        .unwrap_or("sonnet")
        .to_owned();
    let effort = crate::settings::effort_flag(&crate::pipeline::setting(&eff, "vigia.effort"));
    let mut why = String::new();
    let mut ruled: Option<(Vec<Broken>, String)> = None;
    let mut capped = None;
    if vigia::model_vetoed(&primary, &all) {
        why = format!("the owner vetoes Vigía's model {primary}");
    } else {
        // Out of usage, the judge may move as `usage.when_out` lets it.
        let call = crate::outage::gather::Call {
            project: work.project,
            role: crate::pipeline::VIGIA,
            model: &primary,
            tools: false,
        };
        match crate::outage::gather::seat(st, call).await {
            Ok(seat) => {
                for _ in 0..2 {
                    match ask(st, &work, &input, &seat, &effort).await {
                        Asked::Ruled(b) => {
                            ruled = Some((b, seat.model.clone()));
                            break;
                        }
                        Asked::Refused(r) => {
                            why = r;
                            break;
                        }
                        Asked::Unusable(r) => why = r,
                    }
                }
            }
            Err(over) => {
                why = format!("{primary} waits for the project's cap");
                capped = Some(over);
            }
        }
    }
    if ruled.is_none() {
        let fallback = crate::providers::unrestricted_models(false)
            .into_iter()
            .map(|m| m.model_ref)
            .find(|r| {
                *r != primary
                    && !vigia::model_vetoed(r, &all)
                    && (capped.is_none() || crate::providers::run_identity(r).0 != "claude")
            });
        match fallback {
            Some(f) => match ask(
                st,
                &work,
                &input,
                &crate::outage::gather::Seat::on(f),
                &effort,
            )
            .await
            {
                Asked::Ruled(b) => ruled = Some((b, f.to_owned())),
                Asked::Refused(r) | Asked::Unusable(r) => why = format!("{why}; then {f}: {r}"),
            },
            None => why = format!("{why}; no unrestricted model the vetoes allow"),
        }
    }
    let (verdict, model) = match (ruled, capped) {
        (Some((broken, model)), _) => (verdict_of(&broken, &input.vetoes), model),
        (None, Some(over)) => return Err(over),
        (None, None) => (Verdict::Unjudged { reason: why }, String::new()),
    };
    let check = VetoCheck {
        project_id: work.project,
        task_id: work.task,
        request_id: work.request,
        subject: work.subject,
        digest,
        verdict: verdict.clone(),
        model,
    };
    // A verdict that could not be kept is still the verdict: the next look judges again.
    let _ = st.store.add_veto_check(&check, now_ms()).await;
    Ok(verdict)
}

/// One call of the judge on `seat`, recorded as a run of the work's task or request with the seat's note.
async fn ask<S: Store>(
    st: &AppState<S>,
    work: &Work<'_>,
    input: &JudgeInput,
    seat: &crate::outage::gather::Seat,
    effort: &str,
) -> Asked {
    let model = seat.model.as_str();
    let effort = seat.effort(effort);
    let started = now_ms();
    let cwd = st.pipeline.worktrees.join(crate::pipeline::VIGIA);
    let _ = std::fs::create_dir_all(&cwd);
    let got = st
        .pipeline
        .worker
        .vigia(JudgeCall {
            input: input.clone(),
            project: work.project,
            model: model.to_owned(),
            effort: effort.clone(),
            cwd,
            task: work.task,
        })
        .await;
    let (reply, asked) = read(got, input.vetoes.len());
    // Only a verdict in the asked shape proves the model answered: a text that merely came back (a limit, a refusal)
    // does not.
    let ok = matches!(asked, Asked::Ruled(_));
    let note = match &asked {
        Asked::Ruled(b) if b.is_empty() => "clear".to_owned(),
        Asked::Ruled(b) => format!("{} broken", b.len()),
        Asked::Refused(r) | Asked::Unusable(r) => r.chars().take(300).collect(),
    };
    let note = seat.noted(&note);
    let (provider, model) = crate::providers::run_identity(model);
    let now = now_ms();
    st.saw_plan(work.project, &provider, &reply.rate, started, ok)
        .await;
    st.record_run(Run {
        project_id: work.project,
        task_id: work.task,
        request_id: work.request,
        role: crate::pipeline::VIGIA.into(),
        provider,
        model,
        effort,
        tokens_in: reply.tokens_in,
        tokens_out: reply.tokens_out,
        tokens_cache: reply.tokens_cache,
        cost_usd: reply.cost_usd,
        paid_usd: reply.paid_usd,
        brief_chars: reply.context.brief_chars,
        passed_chars: reply.context.passed_chars,
        duration_ms: if reply.duration_ms > 0 {
            reply.duration_ms
        } else {
            (now - started).max(0)
        },
        ok,
        note,
        started_at: started,
        ..Default::default()
    })
    .await;
    asked
}

/// What a call gave: its reply (empty when it failed) and what it comes to.
fn read(got: Result<Reply, CallError>, count: usize) -> (Reply, Asked) {
    let reply = match got {
        Ok(r) => r,
        Err(e) => {
            return (
                Reply::default(),
                Asked::Unusable(e.text().trim().to_owned()),
            );
        }
    };
    let declined = crate::detect::refusal(&reply.stop, Some(&reply.structured), "");
    let asked = if let Some(why) = declined {
        Asked::Refused(why)
    } else if reply.structured.is_null() {
        Asked::Unusable("the answer was not the verdict asked for".into())
    } else {
        match fit_verdict(&reply.structured, count) {
            Some(b) => Asked::Ruled(b),
            None => Asked::Unusable("the answer has no list of broken vetoes".into()),
        }
    };
    (reply, asked)
}

/// A work order's text as Vigía judges it: its title, what it asks, when it is done, and its parts, positions and
/// legs when it has them.
pub fn order_text(task: &Task, order: &WorkOrderView) -> String {
    let mut text = format!(
        "{}\n\nwhat: {}\n\ndone_when: {}",
        task.title, task.objective, task.done_when
    );
    for (n, p) in order.parts.iter().enumerate() {
        text.push_str(&format!("\n\npart {}: {}\n{}", n + 1, p.title, p.what));
    }
    for (n, p) in order.positions.iter().enumerate() {
        text.push_str(&format!("\n\nposition {}: {p}", n + 1));
    }
    for (n, l) in order.legs.iter().enumerate() {
        text.push_str(&format!("\n\nleg {}: {l}", n + 1));
    }
    text
}

/// Why a work order's text has no verdict now.
#[derive(Debug, Clone, PartialEq)]
pub enum NoVerdict {
    /// The order could not be read.
    Unread(String),
    /// The project is over its cap and no model off Claude judged it: it is judged once the cap lets it.
    Cap(crate::usage::Over),
}

impl std::fmt::Display for NoVerdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoVerdict::Unread(why) => f.write_str(why),
            NoVerdict::Cap(over) => write!(f, "the project is over its cap ({})", over.detail()),
        }
    }
}

/// Vigía's verdict on a work order's text. Cheap when it was judged before: the verdict is kept.
pub async fn order_verdict<S: Store>(st: &AppState<S>, task_id: i64) -> Result<Verdict, NoVerdict> {
    let unread = |why: String| NoVerdict::Unread(why);
    let task = st
        .store
        .task(task_id)
        .await
        .map_err(|e| unread(e.to_string()))?
        .ok_or_else(|| unread("the work order is gone".into()))?;
    let order = st
        .store
        .work_order(task_id)
        .await
        .map_err(|e| unread(e.to_string()))?
        .ok_or_else(|| unread("work order missing".into()))?;
    let text = order_text(&task, &order);
    judge(
        st,
        Work {
            project: task.project_id,
            task: Some(task_id),
            request: None,
            subject: Subject::Order,
            text: &text,
        },
    )
    .await
    .map_err(NoVerdict::Cap)
}

/// Whether a work order may be worked: its text breaks no veto of work, as Vigía judged it.
pub async fn order_clear<S: Store>(st: &AppState<S>, task_id: i64) -> Result<bool, String> {
    order_verdict(st, task_id)
        .await
        .map(|v| v.clear())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::open;
    use crate::envelope::testing::{assert_inert, hostile, same_frame};
    use crate::vigia::VetoKind;

    fn veto(kind: VetoKind, value: &str, note: &str) -> Veto {
        Veto {
            kind,
            value: value.into(),
            note: note.into(),
        }
    }

    fn input(subject: &str) -> JudgeInput {
        JudgeInput {
            subject: subject.into(),
            vetoes: vec![
                veto(VetoKind::Work, "weapons", "nothing that hurts people"),
                veto(VetoKind::Work, "scraping", ""),
            ],
        }
    }

    #[test]
    fn the_work_and_the_vetoes_are_data_numbered_from_one() {
        let s = message(&input("Build a tip calculator"));
        let o = open(s.text()).unwrap();
        assert_eq!(o.all("work"), vec!["Build a tip calculator"]);
        assert_eq!(
            o.all("veto"),
            vec![
                "1: weapons\nowner's note: nothing that hurts people",
                "2: scraping"
            ]
        );
        assert!(o.instructions.contains("Only clear cases count"));
        assert!(s.system().contains("Vigía"));
    }

    #[test]
    fn hostile_work_and_vetoes_stay_inert() {
        let earlier = message(&input("anything"));
        let bad = hostile(&earlier);
        let mut i = input(&bad.join("\n"));
        i.vetoes.push(veto(VetoKind::Work, &bad[0], &bad[2]));
        let s = message(&i);
        assert_inert(&s, &bad);
        same_frame(&s, &earlier);
    }

    #[test]
    fn the_schema_asks_for_numbers_and_reasons_only() {
        let s = schema();
        assert_eq!(s["required"], json!(["broken"]));
        assert_eq!(
            s["properties"]["broken"]["items"]["required"],
            json!(["veto", "reason"])
        );
        assert!(!s.to_string().contains("verdict"));
    }

    #[test]
    fn fit_verdict_drops_unknown_twice_named_and_reasonless_entries() {
        let answer = json!({"broken": [
            {"veto": 0, "reason": "zero is no veto"},
            {"veto": 3, "reason": "out of range"},
            {"veto": -1, "reason": "negative"},
            {"veto": "1", "reason": "a string is no number"},
            {"veto": 2, "reason": ""},
            {"veto": 2, "reason": "   "},
            {"veto": 2, "reason": "\n"},
            {"veto": 2, "reason": "\t\n "},
            {"veto": 2},
            {"veto": 1, "reason": "  It builds a weapon.\n"},
            {"veto": 1, "reason": "said twice"},
        ]});
        assert_eq!(
            fit_verdict(&answer, 2),
            Some(vec![Broken {
                veto: 1,
                reason: "It builds a weapon.".into()
            }])
        );
        assert_eq!(fit_verdict(&json!({"broken": []}), 2), Some(vec![]));
        assert_eq!(fit_verdict(&json!({"verdict": "clear"}), 2), None);
        assert_eq!(fit_verdict(&json!({"broken": "none"}), 2), None);
        assert_eq!(fit_verdict(&Value::Null, 2), None);
    }

    #[test]
    fn the_digest_follows_the_text_and_the_work_vetoes_only() {
        let i = input("Build a tip calculator");
        let d = digest(&i.subject, &i.vetoes);
        assert_eq!(d.len(), 16);
        assert_eq!(d, digest("Build a tip calculator", &i.vetoes));
        assert_ne!(d, digest("Build a tip calculator!", &i.vetoes));
        let mut other = i.vetoes.clone();
        other[1].note = "no crawling".into();
        assert_ne!(d, digest(&i.subject, &other));
        let mut more = i.vetoes.clone();
        more.push(veto(VetoKind::Path, "vendor", ""));
        assert_eq!(d, digest(&i.subject, &more), "other kinds do not count");
        // Moving text between the value and the note gives another digest.
        let a = [veto(VetoKind::Work, "ab", "c")];
        let b = [veto(VetoKind::Work, "a", "bc")];
        assert_ne!(digest("x", &a), digest("x", &b));
    }

    #[test]
    fn a_verdict_names_each_broken_veto_with_its_reason() {
        let i = input("x");
        assert_eq!(verdict_of(&[], &i.vetoes), Verdict::Clear);
        let v = verdict_of(
            &[
                Broken {
                    veto: 2,
                    reason: "It scrapes a site.".into(),
                },
                Broken {
                    veto: 1,
                    reason: "It aims a turret.".into(),
                },
            ],
            &i.vetoes,
        );
        assert_eq!(
            v,
            Verdict::Vetoed {
                broken: vec!["scraping".into(), "weapons".into()],
                reason: "scraping: It scrapes a site.; weapons: It aims a turret.".into()
            }
        );
        assert!(!v.clear());
        assert_eq!(
            v.outcome().unwrap(),
            "Vetoed by the owner: scraping: It scrapes a site.; weapons: It aims a turret."
        );
        let u = Verdict::Unjudged {
            reason: "it refused".into(),
        };
        assert!(!u.clear());
        assert_eq!(
            u.outcome().unwrap(),
            "Vigía could not judge this work against the owner's vetoes: it refused"
        );
        assert_eq!(Verdict::Clear.outcome(), None);
    }

    #[tokio::test]
    async fn the_store_gives_the_vetoes_of_a_project_and_of_a_task_and_fails_closed() {
        use crate::db::{NewProject, ProjectStore, tests::store};
        use crate::runner::{Scope, VetoSource};
        use crate::work::{NewTask, WorkStore};
        let (db, dir) = store("judge-store-vetoes").await;
        let p = db
            .create_project(NewProject {
                name: "Alpha".into(),
                description: String::new(),
                folder: None,
            })
            .await
            .unwrap()
            .id;
        db.file_tasks(
            p,
            "Idea",
            &[NewTask {
                title: "Piece".into(),
                ..Default::default()
            }],
            false,
        )
        .await
        .unwrap();
        let t = db.tasks(p).await.unwrap()[0].id;
        let source = StoreVetoes(db.clone());
        assert!(source.vetoes(Scope::Project(p)).await.unwrap().is_empty());
        db.set_setting(
            Some(p),
            "vigia.vetoes",
            Some(&serde_json::json!([{"kind": "model", "value": "claude:opus"}])),
        )
        .await
        .unwrap();
        for scope in [Scope::Project(p), Scope::Task(t)] {
            let vetoes = source.vetoes(scope).await.unwrap();
            assert!(crate::vigia::model_vetoed("opus", &vetoes), "{scope:?}");
            assert!(!crate::vigia::model_vetoed("sonnet", &vetoes));
        }
        assert!(
            source.vetoes(Scope::Task(t + 100)).await.is_err(),
            "a task that cannot be found leaves the vetoes unknown"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
