//! Project direction: Rumbo, its head, reads each request Trina hands over and directs the team. For each request he
//! decides what it is (size, kinds of work, criticality, template), which departments to convene and how their heads
//! work together (relay or council), what each head is told, and records the choices he takes on the owner's behalf
//! in Decisions. The code checks his answer (`plan`), estimates the usage, and either files the plan's tasks for the
//! pipeline or, for a big or costly request, waits on a kickoff page for the owner's go-ahead (`store`). Every call
//! is an envelope (`prompt`) through the Claude Code CLI with read-only tools.
//!
//! Jobs are durable: a request is stored with its job, and a job waits while the project is stopped, the provider's
//! limit lasts or the project is over its cap. A job that fails twice gets a plan made by the code alone, so work
//! always reaches the pipeline.

pub mod plan;
pub mod prompt;
pub mod store;

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::api::{AppState, Store};
use crate::claude::{self, CallError, Procs};
use crate::db::{Window, now_ms};
use crate::departments::{By, DepartmentView, Source, prompt_line};
use crate::envelope::Sealed;
use crate::requests::NOT_HINTED;
use crate::settings;
use crate::work::{Decision, Run, notice_part};

use plan::{
    Answer, FitContext, HeadAnswer, MAX_COUNCIL_ROUNDS, MAX_OBJECTIONS, PARALLEL_CALLS, Plan,
};
use plan::{SpecialistAnswer, Unusable};
pub use store::DirectionStore;
use store::{Consult, CouncilEntry, DirectionInput, Job, NewPlan};

/// A job that failed this many times gets the code's own plan.
pub const MAX_ATTEMPTS: i64 = 2;

/// Who is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seat {
    Rumbo,
    /// A head in council, by department key.
    Head(String),
    /// A specialist, by department key and specialty.
    Specialist(String, String),
}

impl Seat {
    /// The role its runs are recorded under.
    pub fn role(&self) -> &'static str {
        match self {
            Seat::Rumbo => "direction",
            Seat::Head(_) => "head",
            Seat::Specialist(..) => "specialist",
        }
    }
}

/// One call of Project direction.
#[derive(Debug, Clone)]
pub struct DirectorCall {
    pub seat: Seat,
    /// The project whose vetoes bind the call.
    pub project: i64,
    pub message: Sealed,
    pub schema: Value,
    pub model: String,
    /// low … max; empty leaves it to the CLI.
    pub effort: String,
    /// The project's folder; None runs in the scratch folder.
    pub cwd: Option<PathBuf>,
    /// Its key in the list of running calls, for the stop button.
    pub key: i64,
    pub what: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DirectorReply {
    pub structured: Value,
    /// Why the provider ended the answer (`stop_reason`).
    pub stop: String,
    pub model: String,
    pub effort: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tokens_cache: i64,
    pub cost_usd: f64,
    /// What was really charged.
    pub paid_usd: f64,
    /// How much the call was given (`crate::orders::prompt::measure`).
    pub context: crate::orders::prompt::Context,
    pub duration_ms: i64,
    /// What the call said of the plan's usage windows.
    pub rate: Vec<crate::claude::RateSignal>,
}

pub type DirectorFuture<'a> =
    Pin<Box<dyn Future<Output = Result<DirectorReply, CallError>> + Send + 'a>>;

pub trait Director: Send + Sync + 'static {
    fn call(&self, call: DirectorCall) -> DirectorFuture<'_>;
}

/// Project direction through the Claude Code CLI: read-only tools, a JSON schema, no session.
pub struct ClaudeDirector {
    pub exe: Option<PathBuf>,
    pub scratch: PathBuf,
    pub timeout: Duration,
    pub procs: Procs,
    /// The providers and models Rumbo, the heads and the specialists run on.
    pub models: Arc<crate::runner::Models>,
}

impl Director for ClaudeDirector {
    fn call(&self, call: DirectorCall) -> DirectorFuture<'_> {
        Box::pin(async move {
            let cwd = call
                .cwd
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| self.scratch.clone());
            let _ = std::fs::create_dir_all(&cwd);
            let args: Vec<String> = [
                "--tools",
                "Read,Glob,Grep",
                "--allowedTools",
                "Read,Glob,Grep",
            ]
            .map(String::from)
            .into();
            let r = crate::runner::run_agent(
                &self.models,
                crate::runner::AgentCall {
                    scope: crate::runner::Scope::Project(call.project),
                    role: call.seat.role(),
                    exe: self.exe.as_deref(),
                    cwd: &cwd,
                    model: &call.model,
                    effort: &call.effort,
                    schema: Some(call.schema),
                    args,
                    message: call.message,
                    timeout: self.timeout,
                    trace: false,
                    idle_timeout: None,
                    track: Some((&self.procs, call.key)),
                    what: call.what,
                    env: vec![],
                    log: None,
                    text_only: false,
                },
            )
            .await?;
            Ok(DirectorReply {
                structured: r.structured,
                stop: r.stop,
                model: r.model,
                effort: r.effort,
                tokens_in: r.tokens_in,
                tokens_out: r.tokens_out,
                tokens_cache: r.tokens_cache,
                cost_usd: r.cost_usd,
                paid_usd: r.paid_usd,
                context: r.context,
                duration_ms: r.duration_ms,
                rate: r.rate,
            })
        })
    }
}

/// A call's key among the running ones: negative and below every lead's (a lead is minus its project id), one range
/// per request, one slot per seat (0 Rumbo, 1–3 the specialists, 8 and up the heads).
pub fn direction_key(request_id: i64, slot: i64) -> i64 {
    -(1_000_000_000 + request_id * 64 + slot.clamp(0, 63))
}

/// Why a project's jobs are not being worked on now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// This instance has no director (tests): jobs wait.
    NoDirector,
    /// The project is stopped (autorun off, archived) or gone.
    Paused,
    /// The provider's limit lasts: try again after this long.
    Limit(Duration),
    /// The project is over its usage cap: try again after this long.
    Cap(Duration),
    /// Nothing waits.
    Idle,
}

/// Why a job stopped before it had a plan.
#[derive(Debug, Clone, PartialEq)]
enum Stop {
    /// The project was stopped while a call ran: the job waits as it is.
    Stopped,
    Limit(Duration),
    /// The project is over its usage cap and the call would run on Claude: try again after this long.
    Cap(Duration),
    Failed(String),
}

fn db(e: sqlx::Error) -> Stop {
    Stop::Failed(format!("database: {e}"))
}

/// Work on the project's jobs, unless that is going on already. A job that waits for a limit or a cap is tried
/// again when it lifts.
pub fn spawn_direction<S: Store>(st: AppState<S>, project: i64) {
    if st.director.is_none() {
        return;
    }
    let started = st
        .directing
        .lock()
        .map(|mut d| d.insert(project))
        .unwrap_or(false);
    if !started {
        return;
    }
    tokio::spawn(async move {
        let working = crate::steps::step(format!("project direction of project {project}"));
        let gate = run_pending(&st, project).await;
        if let Ok(mut d) = st.directing.lock() {
            d.remove(&project);
        }
        drop(working);
        match gate {
            Gate::Limit(wait) | Gate::Cap(wait) => {
                tokio::time::sleep(wait).await;
                spawn_direction(st, project);
            }
            // A job queued while the last one was being stored is not left waiting.
            Gate::Idle => {
                if matches!(st.store.next_job(project).await, Ok(Some(_))) {
                    spawn_direction(st, project);
                }
            }
            Gate::NoDirector | Gate::Paused => {}
        }
    });
}

/// After a restart: every project with a job waiting.
pub async fn resume<S: Store>(st: &AppState<S>) {
    for project in st.store.pending_projects().await.unwrap_or_default() {
        spawn_direction(st.clone(), project);
    }
}

/// Whether the project may run agents now.
async fn running<S: Store>(st: &AppState<S>, project: i64) -> bool {
    matches!(st.store.project(project).await, Ok(Some(p)) if p.autorun && !p.archived)
}

/// What stops the project's jobs now, if anything: checked before every job, so a gated project calls nobody.
async fn gate<S: Store>(st: &AppState<S>, project: i64) -> Option<Gate> {
    // Out of usage, Rumbo moves as `usage.when_out` lets him, or the jobs wait for the limit to lift.
    let (rumbo, _) = conf(st, project).await.rumbo;
    let call = crate::outage::gather::Call {
        project,
        role: Seat::Rumbo.role(),
        model: &rumbo,
        tools: true,
    };
    // The plan checks the project's cap too, for a Rumbo on Claude: one that moves goes on over it.
    let over = match crate::outage::gather::plan(st, call).await {
        crate::outage::gather::Plan::Wait(crate::outage::gather::Held::Limit(l)) => {
            return Some(Gate::Limit(Duration::from_millis(
                (l.until + crate::usage::LIFT_MARGIN - now_ms()).max(0) as u64,
            )));
        }
        crate::outage::gather::Plan::Wait(crate::outage::gather::Held::Cap(over)) => Some(over),
        crate::outage::gather::Plan::Run(_) => None,
    };
    let now = now_ms();
    if !running(st, project).await {
        return Some(Gate::Paused);
    }
    over.map(|over| Gate::Cap(over.recheck_in(now)))
}

/// Work on the project's jobs, oldest first, until none is left or something stops them. Public for tests.
pub async fn run_pending<S: Store>(st: &AppState<S>, project: i64) -> Gate {
    let Some(director) = st.director.clone() else {
        return Gate::NoDirector;
    };
    loop {
        if let Some(g) = gate(st, project).await {
            return g;
        }
        let job = match st.store.next_job(project).await {
            Ok(Some(job)) => job,
            _ => return Gate::Idle,
        };
        match run_job(st, &director, project, &job).await {
            Ok(()) => {}
            Err(Stop::Stopped) => return Gate::Paused,
            Err(Stop::Limit(wait)) => return Gate::Limit(wait),
            Err(Stop::Cap(wait)) => return Gate::Cap(wait),
            Err(Stop::Failed(why)) => {
                crate::steps::note(format!("direction job {} failed: {why}", job.id));
                let attempts = st.store.count_attempt(job.id).await.unwrap_or(MAX_ATTEMPTS);
                if attempts >= MAX_ATTEMPTS && fall_back(st, project, &job).await.is_err() {
                    // Even the code's own plan could not be stored: the job is closed rather than retried forever.
                    let _ = st.store.finish_jobs(job.request_id, job.id).await;
                }
            }
        }
    }
}

/// The settings a job runs with.
struct Conf {
    autopilot: bool,
    prototype: bool,
    rumbo: (String, String),
    head: (String, String),
    specialist: (String, String),
    /// Whether work a restricted model refuses may move to an unrestricted one (`models.refusals` is not `never`).
    reroute: bool,
    vetoes: Vec<crate::vigia::Veto>,
}

async fn conf<S: Store>(st: &AppState<S>, project: i64) -> Conf {
    let global = st.store.settings(None).await.unwrap_or_default();
    let own = st.store.settings(Some(project)).await.unwrap_or_default();
    let all = settings::effective(&global, &own);
    let text = |k: &str, default: &str| {
        all.iter()
            .find(|e| e.key == k)
            .and_then(|e| e.value.as_str())
            .unwrap_or(default)
            .to_owned()
    };
    let effort = |k: &str| {
        all.iter()
            .find(|e| e.key == k)
            .map(|e| settings::effort_flag(&e.value))
            .unwrap_or_default()
    };
    Conf {
        autopilot: text("project.mode", "auto") != "manual",
        prototype: text(crate::phase::KEY, "product") == "prototype",
        rumbo: (text("direction.model", "opus"), effort("direction.effort")),
        head: (text("head.model", "opus"), effort("head.effort")),
        specialist: (
            text("specialist.model", "sonnet"),
            effort("specialist.effort"),
        ),
        reroute: text("models.refusals", "reroute") != "never",
        vetoes: crate::vigia::vetoes(&crate::pipeline::setting(&all, "vigia.vetoes")),
    }
}

/// What every call of a job shares.
#[derive(Clone)]
struct Ctx<S> {
    st: AppState<S>,
    director: Arc<dyn Director>,
    project: i64,
    request_id: i64,
    code: String,
    cwd: Option<PathBuf>,
    /// The request's number and its title as a notice carries it.
    number: i64,
    title: String,
    /// Whether Rumbo's refusal moves the request to an unrestricted model.
    reroute: bool,
    vetoes: Arc<Vec<crate::vigia::Veto>>,
    /// The model that coordinates the request in Rumbo's place: set from the start when the request has a fallback
    /// already, or by the first refusal. Every call of the request then runs on it.
    fallback: Arc<std::sync::Mutex<Option<String>>>,
}

impl<S: Store> Ctx<S> {
    fn fallback_model(&self) -> Option<String> {
        self.fallback.lock().ok().and_then(|f| f.clone())
    }

    /// One call, its run recorded. A request with a fallback model runs every call on it. When Rumbo himself
    /// refuses, the request moves to the first unrestricted model no veto bars and the same call is made again there.
    async fn ask(
        &self,
        seat: Seat,
        slot: i64,
        (model, effort): &(String, String),
        message: Sealed,
        schema: Value,
        note: String,
    ) -> Result<Value, Stop> {
        let fallback = self.fallback_model();
        // Only Rumbo's own call may move the request: only it keeps a copy of the call for a second try.
        let retry = (fallback.is_none() && seat == Seat::Rumbo && self.reroute)
            .then(|| (message.clone(), schema.clone()));
        let model = fallback.unwrap_or_else(|| model.clone());
        // Out of usage, the call may move as `usage.when_out` lets its role; the envelope stays the same.
        let call = crate::outage::gather::Call {
            project: self.project,
            role: seat.role(),
            model: &model,
            tools: true,
        };
        let on = crate::outage::gather::seat(&self.st, call)
            .await
            .map_err(|over| Stop::Cap(over.recheck_in(now_ms())))?;
        let model = on.model.clone();
        let (structured, stop) = self
            .call_once(&seat, slot, &on, &on.effort(effort), message, schema, &note)
            .await?;
        let Some((message, schema)) = retry else {
            return Ok(structured);
        };
        let Some(reason) = crate::detect::refusal(
            &stop,
            Some(&structured),
            structured["summary"].as_str().unwrap_or_default(),
        ) else {
            return Ok(structured);
        };
        let Some(to) = crate::vigia::first_unrestricted(&self.vetoes) else {
            crate::steps::note(format!(
                "{}: refused by {model}: not moved, no unrestricted model is on offer",
                self.code
            ));
            return Ok(structured);
        };
        // A move that is not on record is not made: a restart would call the model that refused again.
        match self
            .st
            .store
            .set_fallback(self.request_id, "rumbo", to.model_ref, &reason)
            .await
        {
            Ok(true) => {}
            Ok(false) => return Ok(structured),
            Err(e) => {
                crate::steps::note(format!(
                    "{}: refused by {model}: not moved, the move cannot be stored: {e}",
                    self.code
                ));
                return Ok(structured);
            }
        }
        let to_ref = to.model_ref;
        crate::steps::note(format!(
            "{}: Rumbo's {model} refused: coordinated by {to_ref}",
            self.code
        ));
        if let Ok(mut f) = self.fallback.lock() {
            *f = Some(to_ref.to_owned());
        }
        let n = self.number;
        // `fallback|n|<who>|<model>|title`: the owner sees which model now coordinates the request.
        let body = format!(
            "fallback|{n}|rumbo|{}|{}",
            notice_part(to.label),
            self.title
        );
        let _ = self
            .st
            .store
            .add_project_notice(self.project, "fallback", &body, &n.to_string())
            .await;
        announce(&self.st, self.project, n);
        let to = crate::outage::gather::Seat::on(to_ref);
        self.call_once(&seat, slot, &to, &to.effort(effort), message, schema, &note)
            .await
            .map(|(structured, _)| structured)
    }

    /// One call on `on`'s model, its run recorded with `on`'s note: the answer and why it ended. While it
    /// runs the project is watched: stopped, the call is killed (again on every check, in case it registered after the
    /// first kill) and the job waits.
    #[allow(clippy::too_many_arguments)]
    async fn call_once(
        &self,
        seat: &Seat,
        slot: i64,
        on: &crate::outage::gather::Seat,
        effort: &str,
        message: Sealed,
        schema: Value,
        note: &str,
    ) -> Result<(Value, String), Stop> {
        let model = on.model.as_str();
        if !running(&self.st, self.project).await {
            return Err(Stop::Stopped);
        }
        let key = direction_key(self.request_id, slot);
        let role = seat.role();
        let started = now_ms();
        let call = self.director.call(DirectorCall {
            project: self.project,
            what: format!("{note} (project {})", self.project),
            seat: seat.clone(),
            message,
            schema,
            model: model.to_owned(),
            effort: effort.to_owned(),
            cwd: self.cwd.clone(),
            key,
        });
        tokio::pin!(call);
        let mut stopped = false;
        let result = loop {
            tokio::select! {
                r = &mut call => break r,
                _ = tokio::time::sleep(Duration::from_secs(2)) => {
                    if stopped || !running(&self.st, self.project).await {
                        stopped = true;
                        claude::kill_one(&self.st.pipeline.procs, key);
                    }
                }
            }
        };
        if !stopped && !running(&self.st, self.project).await {
            stopped = true;
            claude::kill_one(&self.st.pipeline.procs, key);
        }
        let (provider, used) = crate::providers::run_identity(model);
        let mut run = Run {
            project_id: self.project,
            role: role.into(),
            provider: provider.clone(),
            model: used,
            effort: effort.to_owned(),
            started_at: started,
            request_id: Some(self.request_id),
            ..Run::default()
        };
        let out = match result {
            Ok(r) => {
                self.st
                    .saw_plan(self.project, &provider, &r.rate, started, true)
                    .await;
                run.tokens_in = r.tokens_in;
                run.tokens_out = r.tokens_out;
                run.tokens_cache = r.tokens_cache;
                run.cost_usd = r.cost_usd;
                run.paid_usd = r.paid_usd;
                run.brief_chars = r.context.brief_chars;
                run.passed_chars = r.context.passed_chars;
                run.duration_ms = r.duration_ms;
                run.ok = true;
                run.note = on.noted(note).chars().take(300).collect();
                if stopped {
                    Err(Stop::Stopped)
                } else {
                    Ok((r.structured, r.stop))
                }
            }
            Err(e) => {
                run.duration_ms = (now_ms() - started).max(0);
                let why = match &e {
                    CallError::NotInstalled => "not installed".to_owned(),
                    CallError::Limit(t) => format!("limit: {t}"),
                    CallError::LostSession => "session lost".to_owned(),
                    CallError::Failed(t) | CallError::Stalled(t) | CallError::Cut(t) => t.clone(),
                    CallError::Unavailable(t) => format!("model not available yet: {t}"),
                };
                run.note = on
                    .noted(&format!("{note}: {why}"))
                    .chars()
                    .take(300)
                    .collect();
                match e {
                    _ if stopped => Err(Stop::Stopped),
                    CallError::Limit(t) => {
                        let now = now_ms();
                        let (limit, _) = crate::usage::hit(&self.st.limits, &provider, &t, now);
                        self.st.emit("usage", self.project, json!({}));
                        Err(Stop::Limit(Duration::from_millis(
                            (limit.until + crate::usage::LIFT_MARGIN - now).max(0) as u64,
                        )))
                    }
                    // A local model still loading or downloading: try again in a while, without counting it.
                    CallError::Unavailable(_) => Err(Stop::Limit(Duration::from_secs(120))),
                    _ => Err(Stop::Failed(why)),
                }
            }
        };
        self.st.record_run(run).await;
        out
    }
}

/// One call of several made together: who, its key slot, model and effort, message, answer shape and run note.
type Asked = (Seat, i64, (String, String), Sealed, Value, String);

/// Run several calls at once, at most `PARALLEL_CALLS` together; the answers come back in the calls' order.
async fn ask_all<S: Store>(ctx: &Ctx<S>, calls: Vec<Asked>) -> Vec<Result<Value, Stop>> {
    let permits = Arc::new(tokio::sync::Semaphore::new(PARALLEL_CALLS));
    let mut set = tokio::task::JoinSet::new();
    let n = calls.len();
    for (i, (seat, slot, conf, message, schema, note)) in calls.into_iter().enumerate() {
        let ctx = ctx.clone();
        let permits = permits.clone();
        set.spawn(async move {
            let _permit = permits.acquire_owned().await;
            (i, ctx.ask(seat, slot, &conf, message, schema, note).await)
        });
    }
    let mut out: Vec<Option<Result<Value, Stop>>> = (0..n).map(|_| None).collect();
    while let Some(done) = set.join_next().await {
        if let Ok((i, r)) = done {
            out[i] = Some(r);
        }
    }
    out.into_iter()
        .map(|r| r.unwrap_or_else(|| Err(Stop::Failed("the call did not finish".into()))))
        .collect()
}

/// A department as Rumbo reads it: its line, and whether he may convene it.
fn department_line(d: &DepartmentView) -> String {
    let state = if !d.active && d.source == Source::Owner {
        "not available: the owner switched it off"
    } else if d.active {
        "available, already working in the project"
    } else {
        "available"
    };
    // Songs shape how work orders are written, which planning does not do: they stay out of direction's lines.
    format!("{}; {state}", prompt_line(d, &[]))
}

/// The plan as data for a head or for Rumbo's next call: what it is, who does what and its tasks.
fn plan_json(p: &Plan) -> String {
    json!({
        "size": p.size, "types": p.types, "criticality": p.criticality, "template": p.template,
        "coordination": p.coordination, "summary": p.summary,
        "team": p.team.iter().map(|m| json!({
            "department": m.department, "state": m.state, "why": m.why, "points": m.points,
            "assignment": m.assignment, "context": m.context,
        })).collect::<Vec<_>>(),
        "tasks": p.tasks.iter().map(|t| json!({
            "department": t.department, "title": t.title, "objective": t.objective, "done_when": t.done_when,
            "size": t.size, "after": t.after,
        })).collect::<Vec<_>>(),
        "decisions": p.decisions.iter().map(|d| json!({
            "title": d.decision.title, "about": d.about, "owner_level": d.owner_level,
            "chosen": d.decision.options.first().map(|o| o.label.clone()).unwrap_or_default(),
        })).collect::<Vec<_>>(),
    })
    .to_string()
}

/// The week's usage and what a task of each size costs, as Rumbo reads it.
fn usage_text(costs: &plan::Costs, weekly: Option<&crate::usage::WindowUse>) -> String {
    let mut s = String::new();
    match weekly {
        Some(w) if w.resets_at.is_some() => s.push_str(&format!(
            "The owner's plan has used {:.0}% of this week, with all they do with it; this project may use up to \
             {:.0}%.",
            w.used_pct.unwrap_or(0.0),
            w.cap_pct
        )),
        Some(w) if w.budget_usd > 0.0 => s.push_str(&format!(
            "This week every project together used {:.0}% of the weekly budget of {:.2} USD; this project may use up \
             to {:.0}%.",
            w.used_pct.unwrap_or(0.0),
            w.budget_usd,
            w.cap_pct
        )),
        _ => s.push_str("The week has no usage budget set."),
    }
    for (size, c) in plan::TASK_SIZES.iter().zip(costs.0.iter()) {
        s.push_str(&format!(
            "\nA {size} task usually costs {:.2} USD (from {}).",
            c.usd, c.basis
        ));
    }
    s.push_str(
        "\nThese costs are estimates of what the work would cost paid by use. Under the plan or on local models nothing \
         is charged: never tell the owner they are money spent.",
    );
    s
}

/// One job: plan the request (again), store the plan and say what the owner must know.
async fn run_job<S: Store>(
    st: &AppState<S>,
    director: &Arc<dyn Director>,
    project: i64,
    job: &Job,
) -> Result<(), Stop> {
    let Some(input) = st
        .store
        .direction_input(project, job.number)
        .await
        .map_err(db)?
    else {
        st.store
            .finish_jobs(job.request_id, job.id)
            .await
            .map_err(db)?;
        return Ok(());
    };
    let p = st
        .store
        .project(project)
        .await
        .map_err(db)?
        .ok_or(Stop::Stopped)?;
    let jobs = st.store.pending_jobs(job.request_id).await.map_err(db)?;
    let last = jobs.last().map(|j| j.0).unwrap_or(job.id);
    let owner_note = jobs
        .iter()
        .map(|j| j.1.trim())
        .filter(|n| !n.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let conf = conf(st, project).await;
    let r = &input.request;
    let ctx = Ctx {
        st: st.clone(),
        director: director.clone(),
        project,
        request_id: r.summary.id,
        code: r.summary.code.clone(),
        cwd: p.folder.as_deref().map(PathBuf::from),
        number: r.summary.number,
        title: notice_title(&r.summary),
        reroute: conf.reroute,
        vetoes: Arc::new(conf.vetoes.clone()),
        fallback: Arc::new(std::sync::Mutex::new(stored_fallback(
            &r.summary,
            &conf.vetoes,
        ))),
    };
    // The gate comes before every coordinator: a request that breaks a veto of work, or cannot be judged, reaches
    // none, whoever would coordinate it.
    let verdict = crate::vigia_judge::judge(
        st,
        crate::vigia_judge::Work {
            project,
            task: None,
            request: Some(r.summary.id),
            subject: crate::vigia_judge::Subject::Request,
            text: &r.brief,
        },
    )
    .await
    .map_err(|over| Stop::Cap(over.recheck_in(now_ms())))?;
    if !verdict.clear() {
        return stop_vetoed(&ctx, last, &verdict, input.current.is_some()).await;
    }
    let rules = crate::work::owner_rules(&st.store, project).await;
    let lines: Vec<String> = input
        .departments
        .iter()
        .filter(|d| !NOT_HINTED.contains(&d.key.as_str()))
        .map(department_line)
        .collect();
    let keys: Vec<String> = input
        .departments
        .iter()
        .filter(|d| !(!d.active && d.source == Source::Owner))
        .map(|d| d.key.clone())
        .collect();
    let house: Vec<String> = st
        .store
        .house_departments()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|d| d.key)
        .collect();
    let schema = crate::detect::with_result(prompt::rumbo_schema(&keys, &house), false);
    let costs = plan::median_costs(&st.store.size_costs(project).await.map_err(db)?);
    let report = crate::usage::report(st, project, now_ms())
        .await
        .unwrap_or_default();
    let weekly = report.iter().find(|w| w.window == Window::Weekly);
    let usage = usage_text(&costs, weekly);
    let open_tasks: String = st
        .store
        .tasks(project)
        .await
        .unwrap_or_default()
        .iter()
        .filter(|t| t.parent_id.is_none() && t.state != "done" && t.state != "cancelled")
        .take(40)
        .map(|t| format!("- task [{}] {}\n", t.state, notice_part(&t.title)))
        .collect();
    let owner_decisions: Vec<String> = input.fixed.iter().map(store::Fixed::line).collect();
    let fixed: Vec<String> = input.fixed.iter().map(|f| f.title.clone()).collect();
    // What each head made of its piece, in its own summary; the work orders themselves stay with the head.
    let made_of = match &input.current {
        Some(c) => st.store.head_summaries(c.id).await.unwrap_or_default(),
        None => Default::default(),
    };
    let done_work: Vec<String> = input
        .current
        .iter()
        .flat_map(|c| c.tasks.iter())
        .filter(|t| {
            let state = t.task_state.as_deref().unwrap_or_default();
            // A piece waiting for its orders or for the pieces its head asked for has started.
            let started = matches!(t.task_stage.as_deref(), Some("ordered" | "asked"));
            !state.is_empty()
                && state != "cancelled"
                && (started || !["todo", "paused"].contains(&state))
        })
        .map(|t| {
            let state = match (t.task_state.as_deref(), t.task_stage.as_deref()) {
                (Some("todo"), Some("ordered" | "asked")) => "working",
                (s, _) => s.unwrap_or_default(),
            };
            let line = format!("{} [{state}] ({})", t.title, t.department);
            match t.task_id.and_then(|id| made_of.get(&id)) {
                Some(s) => format!("{line}: {}", notice_part(s)),
                None => line,
            }
        })
        .collect();
    let current = input
        .current
        .as_ref()
        .filter(|c| c.state != "dropped")
        .map(|c| {
            json!({"summary": c.summary, "state": c.state,
                   "team": c.team.iter().filter(|m| m.state == "convened" || m.state == "dismissed")
                       .map(|m| json!({"department": m.department, "points": m.points, "assignment": m.assignment}))
                       .collect::<Vec<_>>(),
                   "tasks": c.tasks.iter().map(|t| json!({"department": t.department, "title": t.title,
                       "size": t.size, "state": t.task_state})).collect::<Vec<_>>()})
            .to_string()
        })
        .unwrap_or_default();
    let open_items: Vec<String> = r
        .open_items
        .iter()
        .enumerate()
        .map(|(i, o)| format!("open:{} {}", i + 1, o.text))
        .collect();
    let base = prompt::RumboInput {
        project: &p.name,
        autopilot: conf.autopilot,
        prototype: conf.prototype,
        rules: &rules,
        departments: &lines,
        request: Some(r),
        terms: &input.terms,
        open_items,
        owner_language: &r.language,
        usage: &usage,
        state: &open_tasks,
        earlier: &input.earlier,
        owner_decisions: &owner_decisions,
        owner_note: &owner_note,
        done_work: &done_work,
        current_plan: &current,
        ..Default::default()
    };
    let parse = |v: Value| serde_json::from_value::<Answer>(v).unwrap_or_default();
    let fit_ctx = |first_call: bool, consulted: bool, council_held: bool| FitContext {
        request: r,
        departments: &input.departments,
        exposed: input.exposed,
        fixed: &fixed,
        first_call,
        consulted,
        council_held,
    };

    // The first plan, and the specialists it asks for.
    let first = ctx
        .ask(
            Seat::Rumbo,
            0,
            &conf.rumbo,
            prompt::rumbo_message(&base),
            schema.clone(),
            format!("{} plan", ctx.code),
        )
        .await?;
    let mut answer = parse(first);
    let asks = plan::consults(&answer, &fit_ctx(true, false, false));
    let mut consults: Vec<Consult> = Vec::new();
    if !asks.is_empty() {
        let calls = asks
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let you_are = input
                    .departments
                    .iter()
                    .find(|d| d.key == a.department)
                    .map(|d| prompt_line(d, &[]))
                    .unwrap_or_else(|| a.department.clone());
                (
                    Seat::Specialist(a.department.clone(), a.specialty.clone()),
                    1 + i as i64,
                    conf.specialist.clone(),
                    prompt::specialist_message(
                        &you_are,
                        &a.specialty,
                        &a.question,
                        r,
                        &input.terms,
                    ),
                    prompt::specialist_schema(),
                    format!("{} consult: {}", ctx.code, a.department),
                )
            })
            .collect();
        let answers = ask_all(&ctx, calls).await;
        for (a, got) in asks.iter().zip(answers) {
            match got {
                Ok(v) => {
                    let s: SpecialistAnswer = serde_json::from_value(v).unwrap_or_default();
                    if !s.answer.trim().is_empty() {
                        consults.push(Consult {
                            department: a.department.clone(),
                            specialty: a.specialty.clone(),
                            question: a.question.clone(),
                            answer: s.answer.trim().to_owned(),
                            evidence: s.evidence.trim().to_owned(),
                        });
                    }
                }
                Err(Stop::Failed(_)) => {}
                Err(stop) => return Err(stop),
            }
        }
        let lines: Vec<String> = consults
            .iter()
            .map(|c| {
                format!(
                    "{} ({}), asked «{}»: {} Evidence: {}",
                    c.department, c.specialty, c.question, c.answer, c.evidence
                )
            })
            .collect();
        let again = ctx
            .ask(
                Seat::Rumbo,
                0,
                &conf.rumbo,
                prompt::rumbo_message(&prompt::RumboInput {
                    specialist_answers: &lines,
                    ..base.clone()
                }),
                schema.clone(),
                format!("{} plan with the specialists", ctx.code),
            )
            .await?;
        answer = parse(again);
    }
    let consulted = !consults.is_empty();

    // What cannot be used, or leaves a point to nobody, gets one corrective call.
    let mut plan = match plan::fit(&answer, &fit_ctx(false, consulted, false)) {
        Ok(p) if p.uncovered.is_empty() => p,
        first_fit => {
            let unusable = first_fit
                .as_ref()
                .err()
                .map(|u| u.reason())
                .unwrap_or_default();
            let uncovered: Vec<String> = match &first_fit {
                Ok(p) => r
                    .points
                    .iter()
                    .filter(|x| p.uncovered.contains(&x.code))
                    .map(|x| format!("{} {}", x.code, x.text))
                    .collect(),
                Err(_) => Vec::new(),
            };
            let raw = serde_json::to_string(&answer_value(&answer)).unwrap_or_default();
            let fixed_answer = ctx
                .ask(
                    Seat::Rumbo,
                    0,
                    &conf.rumbo,
                    prompt::rumbo_message(&prompt::RumboInput {
                        current_plan: &raw,
                        unusable,
                        uncovered: &uncovered,
                        ..base.clone()
                    }),
                    schema.clone(),
                    format!("{} plan corrected", ctx.code),
                )
                .await?;
            let corrected = parse(fixed_answer);
            match (
                plan::fit(&corrected, &fit_ctx(false, consulted, false)),
                first_fit,
            ) {
                (Ok(p), _) => {
                    answer = corrected;
                    p
                }
                (Err(_), Ok(p)) => p,
                (Err(u), Err(_)) => return Err(Stop::Failed(unusable_text(u))),
            }
        }
    };

    // Council: the heads object with evidence and Rumbo rules, two rounds at most.
    let mut council: Vec<CouncilEntry> = Vec::new();
    let mut rounds: u32 = 0;
    if plan.coordination == "council" {
        for round in 1..=MAX_COUNCIL_ROUNDS {
            let heads: Vec<plan::Member> = plan.convened().cloned().collect();
            if heads.is_empty() {
                break;
            }
            rounds = round;
            let shown = plan_json(&plan);
            let calls = heads
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    let you_are = input
                        .departments
                        .iter()
                        .find(|d| d.key == m.department)
                        .map(|d| prompt_line(d, &[]))
                        .unwrap_or_else(|| m.department.clone());
                    (
                        Seat::Head(m.department.clone()),
                        8 + i as i64,
                        conf.head.clone(),
                        prompt::head_message(
                            &you_are,
                            r,
                            &input.terms,
                            &shown,
                            &m.assignment,
                            &m.context,
                        ),
                        prompt::head_schema(),
                        format!("{} council round {round}: {}", ctx.code, m.department),
                    )
                })
                .collect();
            let answers = ask_all(&ctx, calls).await;
            let mut objections: Vec<(String, usize)> = Vec::new();
            for (m, got) in heads.iter().zip(answers) {
                let h: HeadAnswer = match got {
                    Ok(v) => serde_json::from_value(v).unwrap_or_default(),
                    // A head that could not answer takes no part in this round.
                    Err(Stop::Failed(_)) => continue,
                    Err(stop) => return Err(stop),
                };
                let valid: Vec<&plan::Objection> = h
                    .objections
                    .iter()
                    .filter(|o| !o.evidence.trim().is_empty() && !o.about.trim().is_empty())
                    .take(MAX_OBJECTIONS)
                    .collect();
                if valid.is_empty() {
                    council.push(CouncilEntry {
                        round: round as i64,
                        department: m.department.clone(),
                        agreed: true,
                        ..Default::default()
                    });
                    continue;
                }
                for o in valid {
                    objections.push((format!("C{}", objections.len() + 1), council.len()));
                    council.push(CouncilEntry {
                        round: round as i64,
                        department: m.department.clone(),
                        agreed: false,
                        objection: o.about.trim().to_owned(),
                        evidence: o.evidence.trim().to_owned(),
                        change: o.change.trim().to_owned(),
                        ..Default::default()
                    });
                }
            }
            if objections.is_empty() {
                break;
            }
            let lines: Vec<String> = objections
                .iter()
                .map(|(code, at)| {
                    let c = &council[*at];
                    format!(
                        "{code} from {}: {} Evidence: {} Proposed change: {}",
                        c.department, c.objection, c.evidence, c.change
                    )
                })
                .collect();
            let ruled = ctx
                .ask(
                    Seat::Rumbo,
                    0,
                    &conf.rumbo,
                    prompt::rumbo_message(&prompt::RumboInput {
                        current_plan: &shown,
                        objections: &lines,
                        ..base.clone()
                    }),
                    schema.clone(),
                    format!("{} council round {round}: rulings", ctx.code),
                )
                .await;
            let ruled = match ruled {
                Ok(v) => parse(v),
                Err(Stop::Failed(_)) => Answer::default(),
                Err(stop) => return Err(stop),
            };
            let mut changed = false;
            for (code, at) in &objections {
                let found = ruled
                    .rulings
                    .iter()
                    .find(|x| x.objection.trim().eq_ignore_ascii_case(code));
                let ruling = found
                    .map(|x| x.ruling.trim().to_ascii_lowercase())
                    .filter(|x| plan::RULINGS.contains(&x.as_str()))
                    .unwrap_or_else(|| "rejected".into());
                changed |= ruling != "rejected";
                council[*at].reason = found
                    .map(|x| x.reason.trim().to_owned())
                    .filter(|x| !x.is_empty())
                    .unwrap_or_else(|| {
                        "Rumbo did not rule on it: the plan stays as it was.".into()
                    });
                council[*at].ruling = ruling;
            }
            if let Ok(p) = plan::fit(&ruled, &fit_ctx(false, consulted, true)) {
                answer = ruled;
                plan = p;
            } else {
                changed = false;
            }
            if !changed {
                break;
            }
        }
    }
    if rounds > 0 {
        // Basis «heads» is only possible now that the council was held.
        if let Ok(p) = plan::fit(&answer, &fit_ctx(false, consulted, true)) {
            plan = p;
        }
    }
    save(
        st,
        project,
        &input,
        job,
        Saving {
            plan: &plan,
            rounds: rounds as i64,
            consulted,
            council: &council,
            consults: &consults,
            costs: &costs,
            weekly,
            autopilot: conf.autopilot,
            owner_note: &owner_note,
            last,
            fallback: false,
        },
    )
    .await
    .map_err(db)
}

/// The request breaks a veto of work, or Vigía could not judge it: its waiting jobs close and no coordinator is
/// called. With no plan yet it shows as `vetoed`; with one, that plan and its tasks stay as they are and only this
/// replan is not made. The owner is told once per stop which of the two happened and why (`veto` or `unjudged`):
/// `vetoed|n|<cause>|title`, or `replan_vetoed|n|<cause>|title`. When the stop cannot be stored the jobs wait and
/// try again, never going on to a plan of the code's own.
async fn stop_vetoed<S: Store>(
    ctx: &Ctx<S>,
    last: i64,
    verdict: &crate::vigia_judge::Verdict,
    planned: bool,
) -> Result<(), Stop> {
    if let Err(e) = ctx.st.store.veto_request(ctx.request_id, last).await {
        crate::steps::note(format!(
            "{}: stopped by Vigía, which cannot be stored: {e}",
            ctx.code
        ));
        return Err(Stop::Limit(Duration::from_secs(60)));
    }
    let why = verdict.outcome().unwrap_or_default();
    crate::steps::note(format!("{}: {why}", ctx.code));
    let cause = match verdict {
        crate::vigia_judge::Verdict::Vetoed { .. } => "veto",
        _ => "unjudged",
    };
    let n = ctx.number;
    let kind = if planned { "replan_vetoed" } else { "vetoed" };
    let body = format!("{kind}|{n}|{cause}|{}", ctx.title);
    let _ = ctx
        .st
        .store
        .add_project_notice(ctx.project, kind, &body, &format!("{n}|{last}"))
        .await;
    announce(&ctx.st, ctx.project, n);
    Ok(())
}

fn unusable_text(u: Unusable) -> String {
    format!("unusable plan: {}", u.reason())
}

/// An answer as data again, for Rumbo's corrective call.
fn answer_value(a: &Answer) -> Value {
    json!({
        "size": a.size, "types": a.types, "criticality": a.criticality, "template": a.template,
        "coordination": a.coordination, "summary": a.summary, "owner_summary": a.owner_summary,
        "needs_owner": a.needs_owner,
        "team": a.team.iter().map(|t| json!({"department": t.department, "why": t.why, "points": t.points,
            "assignment": t.assignment, "context": t.context})).collect::<Vec<_>>(),
        "left_out": a.left_out.iter().map(|l| json!({"department": l.department, "why": l.why})).collect::<Vec<_>>(),
        "tasks": a.tasks.iter().map(|t| json!({"department": t.department, "title": t.title,
            "objective": t.objective, "done_when": t.done_when, "size": t.size, "after": t.after}))
            .collect::<Vec<_>>(),
        "decisions": a.decisions.iter().map(|d| json!({"title": d.title, "about": d.about})).collect::<Vec<_>>(),
    })
}

struct Saving<'a> {
    plan: &'a Plan,
    rounds: i64,
    consulted: bool,
    council: &'a [CouncilEntry],
    consults: &'a [Consult],
    costs: &'a plan::Costs,
    weekly: Option<&'a crate::usage::WindowUse>,
    autopilot: bool,
    owner_note: &'a str,
    last: i64,
    fallback: bool,
}

/// Store a plan with its estimate, mirror its team in the departments, and tell the owner what needs them.
async fn save<S: Store>(
    st: &AppState<S>,
    project: i64,
    input: &DirectionInput,
    job: &Job,
    s: Saving<'_>,
) -> Result<(), sqlx::Error> {
    let r = &input.request;
    let sizes: Vec<&str> = s.plan.tasks.iter().map(|t| t.size.as_str()).collect();
    let spent = st.store.request_spend(r.summary.id).await?;
    let estimate = plan::estimate(&sizes, s.costs, spent, s.weekly);
    let previous_at_kickoff = input.current.as_ref().is_some_and(|c| c.state == "kickoff");
    let kickoff = !s.fallback
        && plan::needs_kickoff(
            &s.plan.size,
            &estimate,
            s.plan.owner_level(),
            !s.autopilot,
            previous_at_kickoff,
        );
    let tasks = plan::new_tasks(s.plan, r);
    let saved = st
        .store
        .save_plan(NewPlan {
            project,
            request: r,
            plan: s.plan,
            state: if kickoff {
                "kickoff"
            } else if s.fallback {
                "fallback"
            } else {
                "filed"
            },
            council_rounds: s.rounds,
            consulted: s.consulted,
            council: s.council,
            consults: s.consults,
            estimate: &estimate,
            autopilot: s.autopilot,
            owner_note: s.owner_note,
            tasks: &tasks,
            last_job: Some(s.last),
        })
        .await?;
    // The orders of the asked pieces the new plan cancelled stop with them.
    for working in &saved.stopped {
        crate::claude::kill_task(&st.pipeline.procs, *working);
    }
    // The departments follow the plan for this request; the owner's own switches and locked ones stay as they are.
    for m in &s.plan.team {
        let d = input.departments.iter().find(|d| d.key == m.department);
        let owners = d.is_some_and(|d| d.locked || d.owner.is_some());
        if owners {
            continue;
        }
        let set = match m.state.as_str() {
            "convened" => Some(true),
            "left_out" if d.is_some_and(|d| d.active) => Some(false),
            _ => continue,
        };
        let _ = st
            .store
            .set_activation(project, r.summary.number, &m.department, set, By::Rumbo)
            .await;
    }
    for k in &saved.released {
        let _ = st
            .store
            .set_activation(project, r.summary.number, k, None, By::Rumbo)
            .await;
    }
    let n = r.summary.number;
    let title = notice_title(&r.summary);
    let fp = format!("{n}|{}", saved.version);
    if let Some(decision) = saved.decision_id {
        let (kind, body) = if estimate.fits {
            ("kickoff", format!("kickoff|{n}|{decision}|{title}"))
        } else {
            (
                "budget_warn",
                format!(
                    "budget_warn|{n}|{decision}|{}|{title}",
                    estimate.week_pct.map(|p| p.round() as i64).unwrap_or(0)
                ),
            )
        };
        let _ = st.store.add_project_notice(project, kind, &body, &fp).await;
    } else if s.fallback {
        let body = format!("direction_failed|{n}|{title}");
        let _ = st
            .store
            .add_project_notice(project, "direction_failed", &body, &fp)
            .await;
    } else if job.kind == "replan" {
        let body = format!("replanned|{n}|{}|{title}", saved.version);
        let _ = st
            .store
            .add_project_notice(project, "replanned", &body, &fp)
            .await;
    }
    crate::steps::note(format!(
        "{} plan v{}: {} tasks filed, kickoff {}",
        r.summary.code,
        saved.version,
        saved.filed.len(),
        saved.decision_id.is_some()
    ));
    announce(st, project, n);
    st.pipeline.kick();
    Ok(())
}

/// The model a request was moved to when it was stored, checked again against the vetoes now: a model the owner has
/// vetoed since is replaced by the first unrestricted one no veto bars, and none is left when there is no such model.
fn stored_fallback(
    r: &crate::requests::RequestSummary,
    vetoes: &[crate::vigia::Veto],
) -> Option<String> {
    let stored = r.fallback_model.trim();
    if r.fallback.is_empty() || stored.is_empty() {
        return None;
    }
    if !crate::vigia::model_vetoed(stored, vetoes) {
        return Some(stored.to_owned());
    }
    crate::vigia::first_unrestricted(vetoes).map(|m| m.model_ref.to_owned())
}

/// The request's title as a notice carries it: the owner's own, else the team's.
fn notice_title(r: &crate::requests::RequestSummary) -> String {
    crate::requests::notice_title(&r.owner_title, &r.title)
}

/// Tell the interfaces a request's plan changed.
fn announce<S: Store>(st: &AppState<S>, project: i64, number: i64) {
    for kind in [
        "requests",
        "tasks",
        "decisions",
        "messages",
        "projects",
        "departments",
    ] {
        st.emit(kind, project, json!({}));
    }
    st.emit("plan", project, json!({"request": number}));
}

/// The code's own plan, when Rumbo could not plan the request twice.
async fn fall_back<S: Store>(st: &AppState<S>, project: i64, job: &Job) -> Result<(), sqlx::Error> {
    let Some(input) = st.store.direction_input(project, job.number).await? else {
        return st.store.finish_jobs(job.request_id, job.id).await;
    };
    let plan = plan::fallback(&input.request, &input.departments);
    let costs = plan::median_costs(&st.store.size_costs(project).await?);
    let report = crate::usage::report(st, project, now_ms())
        .await
        .unwrap_or_default();
    let last = st
        .store
        .pending_jobs(job.request_id)
        .await?
        .last()
        .map(|j| j.0)
        .unwrap_or(job.id);
    let conf = conf(st, project).await;
    save(
        st,
        project,
        &input,
        job,
        Saving {
            plan: &plan,
            rounds: 0,
            consulted: false,
            council: &[],
            consults: &[],
            costs: &costs,
            weekly: report.iter().find(|w| w.window == Window::Weekly),
            autopilot: conf.autopilot,
            owner_note: "",
            last,
            fallback: true,
        },
    )
    .await
}

// ---- What the owner does --------------------------------------------------------------------------------------------

/// The owner answered one of Project direction's decisions. A kickoff goes ahead or is dropped; a choice taken on
/// the owner's behalf that the owner changes is revoked, and the request is planned again. False when the decision
/// is not Project direction's, so it goes the usual way.
pub async fn owner_chose<S: Store>(st: &AppState<S>, d: &Decision) -> bool {
    let Some(request_id) = d.request_id else {
        return false;
    };
    if d.purpose.is_empty() {
        return false;
    }
    if d.superseded {
        return true;
    }
    let project = d.project_id;
    let chosen = d.options.iter().find(|o| Some(o.id) == d.chosen);
    match d.purpose.as_str() {
        "kickoff" => {
            let Ok(Some(plan)) = st.store.plan_of_decision(d.id).await else {
                return true;
            };
            match chosen.map(|o| o.effect.as_str()) {
                Some("go") => {
                    if let Ok(Some(filed)) = st.store.go_ahead(plan).await {
                        crate::steps::note(format!(
                            "plan {plan}: the owner went ahead, {} tasks",
                            filed.len()
                        ));
                        st.pipeline.kick();
                    }
                }
                Some("dropped") => {
                    if matches!(st.store.drop_plan(plan).await, Ok(true))
                        && let Ok(Some((_, number))) = st.store.request_number(request_id).await
                        && let Ok(Some(view)) = st.store.plan_view(project, number).await
                    {
                        // Nothing of the plan goes on: every choice Rumbo made for the request's departments is cleared.
                        for m in &view.team {
                            let _ = st
                                .store
                                .set_activation(project, number, &m.department, None, By::Rumbo)
                                .await;
                        }
                    }
                }
                _ => {}
            }
        }
        "behalf" => {
            let recommended = d.options.iter().find(|o| o.recommended);
            if let Some(c) = chosen.filter(|c| !c.recommended) {
                let mut note = format!(
                    "The owner changed the choice «{}»: «{}» instead of «{}».",
                    d.title,
                    c.label,
                    recommended.map(|o| o.label.as_str()).unwrap_or_default()
                );
                let notes = crate::api::owner_notes(d);
                if !notes.trim().is_empty() {
                    note.push_str(&format!("\nTheir notes:\n{}", notes.trim_end()));
                }
                if st
                    .store
                    .enqueue(request_id, "replan", &note, Some(d.id))
                    .await
                    .is_ok()
                {
                    spawn_direction(st.clone(), project);
                }
            }
        }
        _ => {}
    }
    if let Ok(Some((_, number))) = st.store.request_number(request_id).await {
        announce(st, project, number);
    }
    true
}

/// The owner commented on one of Project direction's decisions without choosing (or asked for another plan on a
/// kickoff): the request is planned again with the comments. False when the decision is not Project direction's.
pub async fn owner_feedback<S: Store>(st: &AppState<S>, d: &Decision) -> bool {
    let Some(request_id) = d.request_id else {
        return false;
    };
    if d.purpose.is_empty() {
        return false;
    }
    let notes = crate::api::owner_notes(d);
    let note = if notes.trim().is_empty() {
        format!("The owner asked for another plan on «{}».", d.title)
    } else {
        format!(
            "The owner's comments on «{}» (round {}):\n{}",
            d.title,
            d.round,
            notes.trim_end()
        )
    };
    if st
        .store
        .enqueue(request_id, "replan", &note, Some(d.id))
        .await
        .is_err()
    {
        return true;
    }
    let _ = st.store.feedback_sent(d.id).await;
    if let Ok(Some((_, number))) = st.store.request_number(request_id).await {
        announce(st, d.project_id, number);
    }
    spawn_direction(st.clone(), d.project_id);
    true
}

/// The owner switched a department on or off for a request that has a plan: it is planned again.
pub async fn owner_team<S: Store>(
    st: &AppState<S>,
    project: i64,
    number: i64,
    key: &str,
    active: Option<bool>,
) {
    let Ok(Some(view)) = st.store.plan_view(project, number).await else {
        return;
    };
    if !["kickoff", "filed", "fallback"].contains(&view.state.as_str()) {
        return;
    }
    let note = match active {
        Some(true) => format!("The owner asked for the department {key} on this request."),
        Some(false) => format!("The owner switched the department {key} off for this request."),
        None => format!("The owner left the department {key} to Project direction again."),
    };
    if st
        .store
        .enqueue(view.request_id, "replan", &note, None)
        .await
        .is_ok()
    {
        announce(st, project, number);
        spawn_direction(st.clone(), project);
    }
}

/// A task of a plan finished (done or cancelled): the heads whose work is over are released, and the owner hears
/// once when the request goes beyond its estimate or what is left no longer fits the week.
pub async fn after_task<S: Store>(st: &AppState<S>, task: i64) {
    let Ok(Some(a)) = st.store.after_task(task).await else {
        return;
    };
    for k in &a.released {
        let _ = st
            .store
            .set_activation(a.project, a.number, k, None, By::Rumbo)
            .await;
    }
    if !a.over_warned && !a.all_done {
        let spent = st.store.request_spend(a.request_id).await.unwrap_or(0.0);
        let costs = plan::median_costs(&st.store.size_costs(a.project).await.unwrap_or_default());
        let report = crate::usage::report(st, a.project, now_ms())
            .await
            .unwrap_or_default();
        let sizes: Vec<&str> = a.remaining.iter().map(String::as_str).collect();
        let left = plan::estimate(
            &sizes,
            &costs,
            0.0,
            report.iter().find(|w| w.window == Window::Weekly),
        );
        let over = (a.estimate_usd > 0.0 && spent > a.estimate_usd) || !left.fits;
        if over && matches!(st.store.warn_over(a.plan_id).await, Ok(true)) {
            let body = format!("budget_over|{}|{}", a.number, notice_part(&a.owner_title));
            let fp = format!("{}|{}", a.number, a.version);
            let _ = st
                .store
                .add_project_notice(a.project, "budget_over", &body, &fp)
                .await;
        }
    }
    announce(st, a.project, a.number);
}

#[cfg(test)]
mod tests;
