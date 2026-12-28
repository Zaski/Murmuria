//! Running any role on any model. Claude goes through the Claude Code CLI. A local model goes through the same CLI
//! pointed at Ollama's Anthropic Messages API, with the same tools and worktree, one local call at a time so only
//! one local model is ever loaded. An OpenAI-compatible provider takes text-only roles over HTTP. Every call's output
//! goes to an agent log in the data folder.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::claude::{self, CallError, Procs, Reply};
use crate::envelope::Envelope;
use crate::health::ProviderHealth;
use crate::keys::KeyStore;
use crate::ollama::{Ollama, Readiness};
use crate::providers::{self, ModelInfo, ProviderInfo, ProviderKind};

/// Whose vetoes bind an agent call: a project's, named directly or through one of its tasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Project(i64),
    Task(i64),
}

/// The owner's vetoes in effect for a scope, read when a call is about to start. An error means they cannot be
/// known, and the call does not start (the vetoes are a hard limit).
pub trait VetoSource: Send + Sync {
    fn vetoes(
        &self,
        scope: Scope,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<crate::vigia::Veto>, String>> + Send + '_>>;
}

/// A Claude call that runs on paid extra usage: the CLI arguments that keep it under what its grant has left, and
/// what it holds (its project's one slot) until it ends.
pub struct ExtraTicket {
    pub args: Vec<String>,
    pub hold: Box<dyn Send + Sync>,
}

/// What [`ClaudeGate`] says of a Claude call about to start.
pub enum Admission {
    /// Nothing holds Claude for extra usage: the call runs as usual.
    Plan,
    /// It runs on extra usage.
    Extra(ExtraTicket),
    /// Another call of its project runs on extra usage: it waits for that one.
    Busy,
    /// It may not run now; the text is the limit it waits on.
    Refused(String),
}

/// Whether a Claude call may start while Claude is held for extra usage, read when it is about to start.
pub trait ClaudeGate: Send + Sync {
    fn admit<'a>(
        &'a self,
        scope: Scope,
        role: &'a str,
    ) -> Pin<Box<dyn Future<Output = Admission> + Send + 'a>>;
}

/// How often a call waiting for its project's extra usage slot looks again.
const BUSY_RETRY: Duration = Duration::from_secs(2);

/// Everything the runners and the health check share: one per core.
pub struct Models {
    /// Where the gate of [`run_agent`] reads the vetoes; set once by the core. Without one, no call is gated (a
    /// state built for a test, or a tool that has no project).
    pub(crate) veto_source: OnceLock<Arc<dyn VetoSource>>,
    /// Where a Claude call learns whether it may run on extra usage; set once by the core. Without one, no call is
    /// gated.
    pub(crate) claude_gate: OnceLock<Arc<dyn ClaudeGate>>,
    /// For the OpenAI-compatible providers.
    pub http: reqwest::Client,
    pub ollama: Ollama,
    pub keys: KeyStore,
    /// Where agent logs go; None keeps none.
    pub logs: Option<PathBuf>,
    /// The Claude Code CLI, for the health check.
    pub claude: Option<PathBuf>,
    /// Base URLs that replace a provider's own (tests point them at a mock).
    pub endpoints: HashMap<String, String>,
    /// What may be charged now by the providers paid by use (`crate::money`): nothing until it is read.
    pub money: Mutex<crate::money::Money>,
    /// Held by the one local call that may run; the others wait for it.
    pub(crate) gate: tokio::sync::Mutex<()>,
    /// Each provider's last health, with when it was taken.
    pub(crate) health: Mutex<HashMap<&'static str, (Instant, ProviderHealth)>>,
}

fn clients() -> (reqwest::Client, reqwest::Client) {
    let remote = reqwest::Client::builder().build().unwrap_or_default();
    // Ollama is on this computer: never through a proxy.
    let local = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap_or_default();
    (remote, local)
}

impl Models {
    fn with(
        keys: KeyStore,
        logs: Option<PathBuf>,
        claude: Option<PathBuf>,
        ollama_url: String,
        models_dir: Option<PathBuf>,
        endpoints: HashMap<String, String>,
    ) -> Self {
        let (http, local) = clients();
        Self {
            veto_source: OnceLock::new(),
            claude_gate: OnceLock::new(),
            http,
            ollama: Ollama::new(local, ollama_url, models_dir),
            keys,
            logs,
            claude,
            endpoints,
            money: Mutex::default(),
            gate: tokio::sync::Mutex::new(()),
            health: Mutex::default(),
        }
    }

    /// The core's: keys and agent logs in the data folder, Ollama where it is set to listen.
    pub fn new(data_dir: &Path, claude: Option<PathBuf>) -> Self {
        Self::with(
            KeyStore::new(data_dir),
            Some(data_dir.join("logs").join("agents")),
            claude,
            crate::ollama::default_url(),
            crate::ollama::default_models_dir(),
            HashMap::new(),
        )
    }

    /// No keys, no logs and no CLI, with Ollama at its usual address: what a state built without a data folder gets.
    pub fn detached() -> Self {
        Self::with(
            KeyStore::none(),
            None,
            None,
            crate::ollama::default_url(),
            None,
            HashMap::new(),
        )
    }

    /// For tests: keys and logs in `dir`, Ollama's models in `dir/ollama-models`, and endpoints replaced.
    pub fn for_tests(ollama_url: &str, endpoints: HashMap<String, String>, dir: &Path) -> Self {
        Self::with(
            KeyStore::new(dir),
            Some(dir.join("logs").join("agents")),
            None,
            ollama_url.to_owned(),
            Some(dir.join("ollama-models")),
            endpoints,
        )
    }

    /// Where every call reads the owner's vetoes. The first source set stays.
    pub fn set_veto_source(&self, source: Arc<dyn VetoSource>) {
        let _ = self.veto_source.set(source);
    }

    /// Where every Claude call asks whether it may run on extra usage. The first gate set stays.
    pub fn set_claude_gate(&self, gate: Arc<dyn ClaudeGate>) {
        let _ = self.claude_gate.set(gate);
    }

    /// Where a provider's API is.
    pub fn base_url(&self, p: &ProviderInfo) -> String {
        if let Some(u) = self.endpoints.get(p.id) {
            return u.clone();
        }
        match p.kind {
            ProviderKind::OpenAiCompatible { base_url, .. } => base_url.to_owned(),
            ProviderKind::Ollama => self.ollama.url.clone(),
            ProviderKind::ClaudeCli => String::new(),
        }
    }

    /// Forget a provider's health, so the next check asks again.
    pub fn forget_health(&self, provider: &str) {
        if let Ok(mut h) = self.health.lock() {
            h.retain(|k, _| *k != provider);
        }
    }

    fn log(&self, name: Option<&str>, title: &str) -> Option<claude::Log> {
        let path = self.logs.as_ref()?.join(name?);
        claude::Log::open(&path, title, claude::LOG_LIMIT)
    }
}

/// The agent log of a task, and of a project's lead.
pub fn task_log(task: i64) -> String {
    format!("t{task}.log")
}

/// The log of one starling of a work order's formation, next to its order's.
pub fn member_log(task: i64, slot: i64) -> String {
    format!("t{task}-m{slot}.log")
}

pub fn lead_log(project: i64) -> String {
    format!("lead-p{project}.log")
}

/// One agent call, whatever it runs on.
pub struct AgentCall<'a> {
    /// The Claude Code CLI; None when it is not installed.
    pub exe: Option<&'a Path>,
    pub cwd: &'a Path,
    /// Whose vetoes the call is held to.
    pub scope: Scope,
    /// The role its run is recorded as ("starling", "lead"…).
    pub role: &'a str,
    /// A model ref (see [`providers`]).
    pub model: &'a str,
    /// The effort for the provider, as [`providers::effort_for`] gives it.
    pub effort: &'a str,
    /// The JSON shape its answer must have.
    pub schema: Option<Value>,
    /// The CLI's tool arguments (`--tools`, `--allowedTools`…), after the system prompt.
    pub args: Vec<String>,
    /// The sealed message: the role's system prompt and the text, its data in blocks.
    pub message: crate::envelope::Sealed,
    pub timeout: Duration,
    pub trace: bool,
    pub idle_timeout: Option<Duration>,
    pub track: Option<(&'a Procs, i64)>,
    /// Who is called and for what ("builder for task 7").
    pub what: String,
    pub env: Vec<(String, String)>,
    /// The agent log's file name in the logs folder.
    pub log: Option<String>,
    /// The role works from its prompt alone, so a provider without tools may take it.
    pub text_only: bool,
}

/// The environment of a local call: the CLI talks to Ollama instead of Anthropic, and every model it might ask for
/// on the side (a small fast one, subagents) is the same local model, so no second model is ever loaded.
pub fn local_env(ollama_url: &str, model: &str) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = vec![
        ("ANTHROPIC_BASE_URL".into(), ollama_url.into()),
        ("ANTHROPIC_AUTH_TOKEN".into(), "ollama".into()),
        ("ANTHROPIC_API_KEY".into(), String::new()),
        (
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".into(),
            "1".into(),
        ),
    ];
    for k in [
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        "ANTHROPIC_SMALL_FAST_MODEL",
        "CLAUDE_CODE_SUBAGENT_MODEL",
    ] {
        env.push((k.into(), model.into()));
    }
    env
}

/// How far a Claude session may grow, in tokens, before the CLI sums it up and goes on from the summary. Each step
/// reads the whole session again, so a long one left to the CLI's own size (several hundred thousand) costs most of
/// what an order costs. The CLI takes 100,000 at least.
const SESSION_WINDOW: u32 = 150_000;

/// The environment of a call to Claude: the caller's, [`SESSION_WINDOW`] and the plan, unless the caller set its own.
fn claude_env(mut env: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut or = |key: &str, value: String| {
        if !env.iter().any(|(k, _)| k == key) {
            env.push((key.into(), value));
        }
    };
    or(
        "CLAUDE_CODE_AUTO_COMPACT_WINDOW",
        SESSION_WINDOW.to_string(),
    );
    // A key left in the computer's environment would charge every call by use instead of using the plan.
    or("ANTHROPIC_API_KEY", String::new());
    env
}

/// The CLI's arguments for a call: its system prompt, its tools, its schema.
fn cli_args(c: &AgentCall<'_>) -> Vec<String> {
    let mut args = Vec::new();
    args.extend(c.args.iter().cloned());
    if let Some(s) = &c.schema {
        args.extend(["--json-schema".to_owned(), s.to_string()]);
    }
    args
}

/// A call that waits before it starts (for the local model, or on an HTTP answer), tracked with pid 0 so pause,
/// cancel and panic can stop it: they remove its entry, and the wait gives up.
struct Waiting<'a> {
    track: Option<(&'a Procs, i64)>,
}

const STOP_CHECK: Duration = Duration::from_millis(500);

impl<'a> Waiting<'a> {
    fn new(track: Option<(&'a Procs, i64)>) -> Self {
        if let Some((procs, key)) = track
            && let Ok(mut p) = procs.lock()
        {
            p.insert(key, 0);
        }
        Self { track }
    }

    fn stopped(&self) -> bool {
        self.track.is_some_and(|(procs, key)| {
            procs.lock().map(|p| !p.contains_key(&key)).unwrap_or(false)
        })
    }

    /// Wait for `fut`, unless the call is stopped first.
    async fn until<F: Future>(&self, fut: F) -> Result<F::Output, CallError> {
        tokio::pin!(fut);
        loop {
            tokio::select! {
                out = &mut fut => return Ok(out),
                _ = tokio::time::sleep(STOP_CHECK) => {
                    if self.stopped() {
                        return Err(CallError::Failed("stopped before it started".into()));
                    }
                }
            }
        }
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        // Only its own mark: a process the CLI started under the key is the CLI's to remove.
        if let Some((procs, key)) = self.track
            && let Ok(mut p) = procs.lock()
            && p.get(&key) == Some(&0)
        {
            p.remove(&key);
        }
    }
}

/// Run one agent call and, when its answer comes without some of the fields it must have, ask for those once more in
/// the same session: only them, never the work again. An answer still without them is returned as it is.
///
/// Every call passes here, so this is where its size is measured: on the answer, or, for a call that made one and
/// gave none, on what it spent ([`claude::take_spent`]).
pub async fn run_agent(models: &Models, c: AgentCall<'_>) -> Result<Reply, CallError> {
    let context = crate::orders::prompt::measure(&c.message);
    let track = c.track;
    match ask_for_gaps(models, c).await {
        Ok(reply) => Ok(Reply { context, ..reply }),
        Err(e) => {
            // A call that never started has no run to measure, and leaves nothing behind for another to take.
            if let (Some((procs, key)), false) = (
                track,
                matches!(e, CallError::NotInstalled | CallError::Unavailable(_)),
            ) {
                claude::keep_context(procs, key, context);
            }
            Err(e)
        }
    }
}

/// The call, and the one more for the fields its answer left out.
async fn ask_for_gaps(models: &Models, c: AgentCall<'_>) -> Result<Reply, CallError> {
    let Some(schema) = c.schema.clone() else {
        return one_call(models, c).await;
    };
    let again = AgentCall {
        scope: c.scope,
        role: c.role,
        exe: c.exe,
        cwd: c.cwd,
        model: c.model,
        effort: c.effort,
        schema: None,
        args: c.args.clone(),
        message: Envelope::new(ASKED_AGAIN).say(ASK_AGAIN).seal(),
        what: format!("{}: the fields it left out", c.what),
        timeout: c.timeout,
        trace: c.trace,
        idle_timeout: c.idle_timeout,
        track: c.track,
        env: c.env.clone(),
        log: c.log.clone(),
        text_only: c.text_only,
    };
    let mut reply = one_call(models, c).await?;
    let gaps = crate::protocol::gaps(&schema, &reply.structured);
    let (false, Some(session)) = (
        gaps.is_empty() || reply.stop == crate::detect::STOP_REFUSAL,
        reply.session_id.clone(),
    ) else {
        return Ok(reply);
    };
    crate::steps::note(format!(
        "{}: asked again for {}",
        again.what,
        gaps.join(", ")
    ));
    let mut args = again.args.clone();
    if let Some(at) = args.iter().position(|a| a == "--resume") {
        args.drain(at..(at + 2).min(args.len()));
    }
    args.extend(["--resume".into(), session]);
    let more = AgentCall {
        schema: Some(crate::protocol::only(&schema, &gaps)),
        args,
        ..again
    };
    match one_call(models, more).await {
        Ok(more) => add_fields(&mut reply, more),
        Err(e) => crate::steps::note(format!("the fields left out did not come: {}", e.text())),
    }
    Ok(reply)
}

/// What a session is told when its answer lacked fields.
const ASKED_AGAIN: &str =
    "Your last answer in this session came without some of the fields it must have.";
const ASK_AGAIN: &str =
    "Give only those fields now, about the work you have just done. Do no more work.";

/// The fields that came the second time, put in the first answer, with what that second call used.
fn add_fields(reply: &mut Reply, more: Reply) {
    if !reply.structured.is_object() {
        reply.structured = serde_json::json!({});
    }
    if let (Some(all), Some(new)) = (
        reply.structured.as_object_mut(),
        more.structured.as_object(),
    ) {
        for (k, v) in new {
            all.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    reply.session_id = more.session_id.or(reply.session_id.take());
    reply.tokens_in += more.tokens_in;
    reply.tokens_out += more.tokens_out;
    reply.tokens_cache += more.tokens_cache;
    reply.cost_usd += more.cost_usd;
    reply.paid_usd += more.paid_usd;
    reply.duration_ms += more.duration_ms;
    reply.tools.extend(more.tools);
    reply.rate.extend(more.rate);
}

/// One agent call on the model its ref names. Every role's call passes here, so this is where a model the project's
/// vetoes name is refused before anything starts.
async fn one_call(models: &Models, c: AgentCall<'_>) -> Result<Reply, CallError> {
    if let Some(source) = models.veto_source.get() {
        let vetoes = source
            .vetoes(c.scope)
            .await
            .map_err(|e| CallError::Failed(format!("the owner's vetoes cannot be read: {e}")))?;
        if crate::vigia::model_vetoed(c.model, &vetoes) {
            return Err(CallError::Failed(format!(
                "model {} is vetoed by the owner",
                c.model
            )));
        }
    }
    let Some((provider, model)) = providers::resolve(c.model) else {
        return Err(CallError::Failed(format!("unknown model {}", c.model)));
    };
    match provider.kind {
        ProviderKind::ClaudeCli => {
            let exe = c.exe.ok_or(CallError::NotInstalled)?;
            let (_, id) = providers::parse_ref(c.model).unwrap_or(("claude", c.model));
            // Held until the call ends: while it runs, no other call of its project starts on extra usage.
            let ticket = admit(models, c.scope, c.role, c.track).await?;
            let mut args = cli_args(&c);
            if let Some(t) = &ticket {
                args.extend(t.args.iter().cloned());
            }
            let log = models.log(
                c.log.as_deref(),
                &claude::log_title(&c.what, provider.id, id, c.effort),
            );
            claude::run(claude::Call {
                exe,
                cwd: c.cwd,
                model: id,
                effort: c.effort,
                args,
                message: c.message,
                timeout: c.timeout,
                trace: c.trace,
                idle_timeout: c.idle_timeout,
                track: c.track,
                what: c.what,
                env: claude_env(c.env),
                log,
            })
            .await
        }
        ProviderKind::Ollama => match model {
            Some(m) => run_local(models, c, m).await,
            None => Err(CallError::Failed(format!("unknown model {}", c.model))),
        },
        ProviderKind::OpenAiCompatible { .. } => match model {
            Some(m) => run_remote(models, c, provider, m).await,
            None => Err(CallError::Failed(format!("unknown model {}", c.model))),
        },
    }
}

/// Whether a Claude call of `role` may start: as usual, on extra usage with its ticket, or not now (a limit it waits
/// on). A call whose project already has one on extra usage waits for it, unless it is stopped first.
pub(crate) async fn admit(
    models: &Models,
    scope: Scope,
    role: &str,
    track: Option<(&Procs, i64)>,
) -> Result<Option<ExtraTicket>, CallError> {
    let Some(gate) = models.claude_gate.get() else {
        return Ok(None);
    };
    let mut waiting = None;
    loop {
        match gate.admit(scope, role).await {
            Admission::Plan => return Ok(None),
            Admission::Extra(ticket) => return Ok(Some(ticket)),
            Admission::Refused(limit) => return Err(CallError::Limit(limit)),
            Admission::Busy => {
                waiting
                    .get_or_insert_with(|| Waiting::new(track))
                    .until(tokio::time::sleep(BUSY_RETRY))
                    .await?;
            }
        }
    }
}

/// A local model through the Claude CLI and Ollama, one at a time.
async fn run_local(models: &Models, c: AgentCall<'_>, m: &ModelInfo) -> Result<Reply, CallError> {
    let exe = c.exe.ok_or(CallError::NotInstalled)?;
    let waiting = Waiting::new(c.track);
    let step = crate::steps::step(format!("{} ({} on ollama)", c.what, m.id));
    let _gate = match models.gate.try_lock() {
        Ok(g) => g,
        Err(_) => {
            step.say("waiting for the local model in use");
            waiting.until(models.gate.lock()).await?
        }
    };
    let ollama = &models.ollama;
    match waiting.until(ollama.readiness(m.id)).await? {
        Readiness::Ready { .. } => {}
        Readiness::Down => return Err(CallError::Unavailable("down".into())),
        Readiness::Downloading => return Err(CallError::Unavailable("downloading".into())),
        Readiness::Missing => {
            return Err(CallError::Failed(format!(
                "the local model {} is not on this computer: run `ollama pull {}`",
                m.id, m.id
            )));
        }
        Readiness::TooOld(v) => {
            return Err(CallError::Failed(format!(
                "Ollama {v} is too old for local models (0.14 or newer is needed): update it, then run `ollama pull {}`",
                m.id
            )));
        }
    }
    // Only one local model in memory: whatever else is loaded (by Murmuria or anyone) goes first.
    let loaded = waiting.until(ollama.ps()).await?.unwrap_or_default();
    for other in loaded
        .iter()
        .filter(|l| !crate::ollama::same_model(l, m.id))
    {
        step.say(format!("unloading {other}"));
        let _ = waiting.until(ollama.unload(other)).await?;
    }
    if waiting.stopped() {
        return Err(CallError::Failed("stopped before it started".into()));
    }
    drop(step);
    let mut env = c.env.clone();
    env.extend(local_env(&ollama.url, m.id));
    let log = models.log(
        c.log.as_deref(),
        &claude::log_title(&c.what, "ollama", m.id, ""),
    );
    // Local models are slow: twice the time.
    let out = claude::run(claude::Call {
        exe,
        cwd: c.cwd,
        model: m.id,
        effort: "",
        args: cli_args(&c),
        message: c.message,
        timeout: c.timeout * 2,
        trace: c.trace,
        idle_timeout: c.idle_timeout.map(|d| d * 2),
        track: c.track,
        what: c.what,
        env,
        log,
    })
    .await;
    match out {
        Ok(mut e) => {
            // The CLI makes up a cost for a model it does not know: a local run costs nothing.
            e.cost_usd = 0.0;
            e.paid_usd = 0.0;
            e.rate = Vec::new();
            e.model = m.id.to_owned();
            e.effort = String::new();
            Ok(e)
        }
        // Never Claude's limit: Ollama was busy.
        Err(CallError::Limit(_)) => Err(CallError::Unavailable("busy".into())),
        Err(e) => Err(e),
    }
}

/// A text-only role on an OpenAI-compatible provider.
async fn run_remote(
    models: &Models,
    c: AgentCall<'_>,
    p: &ProviderInfo,
    m: &ModelInfo,
) -> Result<Reply, CallError> {
    if !c.text_only {
        return Err(CallError::Failed(format!(
            "{} only takes roles without tools: pick a Claude or local model for this role",
            p.name
        )));
    }
    let Some(key) = models.keys.get(p.id) else {
        return Err(CallError::Failed(format!(
            "{} is not connected: add its key in Settings",
            p.name
        )));
    };
    // It is charged by use: never without the owner's limit, nor past it.
    let money = models.money.lock().map(|m| *m).unwrap_or_default();
    if let Some(why) = money.refuses() {
        return Err(CallError::Failed(why));
    }
    // Only the levels this provider takes.
    let effort = providers::effort_for(c.model, c.effort);
    let waiting = Waiting::new(c.track);
    let title = claude::log_title(&c.what, p.id, m.id, &effort);
    let log = models.log(c.log.as_deref(), &title);
    let base = models.base_url(p);
    let step = crate::steps::step(title);
    let out = waiting
        .until(crate::openai::chat(
            &models.http,
            crate::openai::Chat {
                provider: p,
                model: m,
                base: &base,
                key: &key,
                system: c.message.system(),
                prompt: c.message.text(),
                schema: c.schema.as_ref(),
                effort: &effort,
                timeout: c.timeout,
            },
        ))
        .await?;
    let line = match &out {
        Ok(e) => format!(
            "-- answered: {} tokens in, {} out, {} cached\n{}\n",
            e.tokens_in, e.tokens_out, e.tokens_cache, e.result
        ),
        Err(e) => format!("-- failed: {}\n", e.text()),
    };
    step.say(line.lines().next().unwrap_or_default());
    if let Some(l) = &log {
        l.write(line.as_bytes());
    }
    out
}

#[cfg(test)]
pub(crate) mod testing {
    use std::path::{Path, PathBuf};

    /// A stand-in for the Claude CLI in `dir`. Each run appends its arguments to `dir/args.txt`, writes `start` and
    /// `end` around a short sleep to `dir/times.txt`, and prints one result line whose structured output echoes the
    /// environment a local run gets, with a made-up cost and model.
    pub(crate) fn fake_claude(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let result = r#"{"type":"result","is_error":false,"result":"done","session_id":"s1","total_cost_usd":1.5,"duration_ms":10,"usage":{"input_tokens":10,"output_tokens":5},"modelUsage":{"invented-model":{"costUSD":1.5}},"structured_output":{"summary":"made it","base":"BASE","token":"TOKEN","small":"SMALL"}}"#;
        #[cfg(windows)]
        {
            let line = result
                .replace("BASE", "%ANTHROPIC_BASE_URL%")
                .replace("TOKEN", "%ANTHROPIC_AUTH_TOKEN%")
                .replace("SMALL", "%ANTHROPIC_SMALL_FAST_MODEL%");
            let p = dir.join("claude.cmd");
            std::fs::write(
                &p,
                format!(
                    "@echo off\r\n>>\"%~dp0args.txt\" echo %*\r\n>>\"%~dp0times.txt\" echo start\r\n\
                     ping -n 2 127.0.0.1 >nul\r\n>>\"%~dp0times.txt\" echo end\r\necho {line}\r\n"
                ),
            )
            .unwrap();
            p
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            let line = result
                .replace("BASE", "${ANTHROPIC_BASE_URL}")
                .replace("TOKEN", "${ANTHROPIC_AUTH_TOKEN}")
                .replace("SMALL", "${ANTHROPIC_SMALL_FAST_MODEL}");
            let p = dir.join("claude");
            std::fs::write(
                &p,
                format!(
                    "#!/bin/sh\nd=\"$(dirname \"$0\")\"\necho \"$*\" >> \"$d/args.txt\"\necho start >> \"$d/times.txt\"\n\
                     sleep 1\necho end >> \"$d/times.txt\"\ncat <<EOF\n{line}\nEOF\n"
                ),
            )
            .unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        }
    }

    /// Every run's arguments, one line each.
    pub(crate) fn args(dir: &Path) -> Vec<String> {
        std::fs::read_to_string(dir.join("args.txt"))
            .map(|s| s.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    pub(crate) fn times(dir: &Path) -> Vec<String> {
        std::fs::read_to_string(dir.join("times.txt"))
            .map(|s| s.lines().map(|l| l.trim().to_owned()).collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use crate::ollama::testing::{Mock, serve};
    use std::sync::Arc;

    fn call<'a>(exe: &'a Path, cwd: &'a Path, model: &'a str, effort: &'a str) -> AgentCall<'a> {
        AgentCall {
            exe: Some(exe),
            cwd,
            scope: Scope::Project(1),
            role: "starling",
            model,
            effort,
            schema: Some(serde_json::json!({"type": "object"})),
            args: vec!["--tools".into(), "Read".into()],
            message: crate::envelope::Envelope::new("You build.")
                .say("Do it")
                .seal(),
            timeout: Duration::from_secs(30),
            trace: false,
            idle_timeout: None,
            track: None,
            what: "builder for task 7".into(),
            env: vec![],
            log: Some(task_log(7)),
            text_only: false,
        }
    }

    async fn ollama_with(pulled: &[&str], loaded: &[&str]) -> (String, Mock) {
        let mock = Mock {
            version: "0.40.25".into(),
            pulled: pulled.iter().map(|s| s.to_string()).collect(),
            loaded: Arc::new(std::sync::Mutex::new(
                loaded.iter().map(|s| s.to_string()).collect(),
            )),
            ..Default::default()
        };
        (serve(mock.clone()).await, mock)
    }

    const QWEN: &str = "qwen3.8:27b";
    const ABLITERATED: &str = "huihui_ai/qwen3.8-abliterated:27b";

    #[tokio::test]
    async fn a_claude_ref_runs_the_cli_as_it_is_with_its_effort() {
        let dir = crate::db::tests::temp_dir("runner-claude");
        let exe = fake_claude(&dir.join("bin"));
        let models = Models::for_tests("http://127.0.0.1:9", HashMap::new(), &dir);
        let env = run_agent(&models, call(&exe, &dir, "sonnet", "high"))
            .await
            .unwrap();
        assert_eq!(env.cost_usd, 1.5);
        assert_eq!(env.structured["token"], "", "no Ollama environment");
        let a = args(&dir.join("bin")).join("\n");
        assert!(
            a.contains("--model sonnet") && a.contains("--effort high"),
            "{a}"
        );
        assert!(
            a.contains("--append-system-prompt") && a.contains("--json-schema"),
            "{a}"
        );
        let log = std::fs::read_to_string(dir.join("logs/agents/t7.log")).unwrap();
        assert!(log.starts_with("== builder for task 7 (claude sonnet, high effort) at "));
        assert!(
            log.contains("\"made it\"") && !log.contains("Do it"),
            "{log}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_local_ref_runs_the_cli_against_ollama_alone_and_free() {
        let dir = crate::db::tests::temp_dir("runner-local");
        let exe = fake_claude(&dir.join("bin"));
        let (url, mock) = ollama_with(&[QWEN, ABLITERATED], &[ABLITERATED]).await;
        let models = Models::for_tests(&url, HashMap::new(), &dir);
        let env = run_agent(&models, call(&exe, &dir, "ollama:qwen3.8:27b", ""))
            .await
            .unwrap();
        assert_eq!(env.structured["base"], url.as_str());
        assert_eq!(env.structured["token"], "ollama");
        assert_eq!(
            env.structured["small"], QWEN,
            "side requests use the same model"
        );
        assert_eq!(
            (env.cost_usd, env.model.as_str(), env.effort.as_str()),
            (0.0, QWEN, "")
        );
        let a = args(&dir.join("bin")).join("\n");
        assert!(
            a.contains("--model qwen3.8:27b") && !a.contains("--effort"),
            "{a}"
        );
        // The other loaded model went first.
        let unloaded = mock.unloaded.lock().unwrap().clone();
        assert_eq!(
            unloaded,
            vec![serde_json::json!({"model": ABLITERATED, "keep_alive": 0})]
        );
        let log = std::fs::read_to_string(dir.join("logs/agents/t7.log")).unwrap();
        assert!(
            log.starts_with("== builder for task 7 (ollama qwen3.8:27b) at "),
            "{log}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn local_calls_run_one_after_the_other() {
        let dir = crate::db::tests::temp_dir("runner-gate");
        let exe = fake_claude(&dir.join("bin"));
        let (url, _) = ollama_with(&[QWEN, ABLITERATED], &[]).await;
        let models = Models::for_tests(&url, HashMap::new(), &dir);
        let (a, b) = tokio::join!(
            run_agent(&models, call(&exe, &dir, "ollama:qwen3.8:27b", "")),
            run_agent(
                &models,
                call(&exe, &dir, "ollama:huihui_ai/qwen3.8-abliterated:27b", "")
            ),
        );
        assert!(a.is_ok() && b.is_ok());
        assert_eq!(times(&dir.join("bin")), ["start", "end", "start", "end"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_model_still_downloading_waits_and_a_missing_one_fails() {
        let dir = crate::db::tests::temp_dir("runner-download");
        let exe = fake_claude(&dir.join("bin"));
        let (url, _) = ollama_with(&[], &[]).await;
        let models = Models::for_tests(&url, HashMap::new(), &dir);
        let missing = run_agent(&models, call(&exe, &dir, "ollama:qwen3.8:27b", "")).await;
        assert!(
            matches!(&missing, Err(CallError::Failed(t)) if t.contains("ollama pull qwen3.8:27b")),
            "{missing:?}"
        );
        let blobs = dir.join("ollama-models").join("blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        std::fs::write(blobs.join("sha256-1-partial"), "").unwrap();
        let waiting = run_agent(&models, call(&exe, &dir, "ollama:qwen3.8:27b", "")).await;
        assert_eq!(waiting, Err(CallError::Unavailable("downloading".into())));
        let down = Models::for_tests(
            &crate::ollama::testing::closed_port().await,
            HashMap::new(),
            &dir,
        );
        let got = run_agent(&down, call(&exe, &dir, "ollama:qwen3.8:27b", "")).await;
        assert_eq!(got, Err(CallError::Unavailable("down".into())));
        assert!(args(&dir.join("bin")).is_empty(), "the CLI never started");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_call_stopped_while_it_waits_for_the_local_model_never_starts() {
        let dir = crate::db::tests::temp_dir("runner-stop");
        let exe = fake_claude(&dir.join("bin"));
        let (url, _) = ollama_with(&[QWEN], &[]).await;
        let models = Models::for_tests(&url, HashMap::new(), &dir);
        let procs = Procs::default();
        let held = models.gate.lock().await;
        let mut c = call(&exe, &dir, "ollama:qwen3.8:27b", "");
        c.track = Some((&procs, 7));
        let started = Instant::now();
        let (got, ()) = tokio::join!(run_agent(&models, c), async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(
                procs.lock().unwrap().get(&7),
                Some(&0),
                "tracked while it waits"
            );
            assert!(claude::kill_one(&procs, 7));
        });
        drop(held);
        assert_eq!(
            got,
            Err(CallError::Failed("stopped before it started".into()))
        );
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(args(&dir.join("bin")).is_empty());
        assert!(procs.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_remote_provider_takes_only_text_roles_and_needs_its_key() {
        let dir = crate::db::tests::temp_dir("runner-remote");
        let exe = fake_claude(&dir.join("bin"));
        let models = Models::for_tests("http://127.0.0.1:9", HashMap::new(), &dir);
        let tools = run_agent(&models, call(&exe, &dir, "openai:gpt-5", "")).await;
        assert!(
            matches!(&tools, Err(CallError::Failed(t)) if t.contains("only takes roles without tools")),
            "{tools:?}"
        );
        let mut text = call(&exe, &dir, "openai:gpt-5", "");
        text.text_only = true;
        assert_eq!(
            run_agent(&models, text).await,
            Err(CallError::Failed(
                "OpenAI is not connected: add its key in Settings".into()
            ))
        );
        assert!(args(&dir.join("bin")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_claude_session_is_summed_up_before_it_grows_too_long() {
        let key = "CLAUDE_CODE_AUTO_COMPACT_WINDOW";
        let own = ("CARGO_TARGET_DIR".to_owned(), "target".to_owned());
        assert_eq!(
            claude_env(vec![own.clone()]),
            [
                own,
                (key.to_owned(), "150000".to_owned()),
                ("ANTHROPIC_API_KEY".to_owned(), String::new())
            ]
        );
        let set = vec![
            (key.to_owned(), "200000".to_owned()),
            ("ANTHROPIC_API_KEY".to_owned(), "k".to_owned()),
        ];
        assert_eq!(claude_env(set.clone()), set, "a caller may set its own");
    }

    #[tokio::test]
    async fn the_coach_on_a_remote_model_reaches_it_with_the_stored_key() {
        use crate::pipeline::RememberInput;
        use crate::pipeline::{ClaudeWorker, Worker};
        let dir = crate::db::tests::temp_dir("runner-coach");
        let answer = crate::openai::testing::answer(
            r#"{"lessons": [{"text": "Build the button.", "area": "interface", "teaches": "habit", "expires": false}]}"#,
            serde_json::json!({}),
        );
        let (base, seen) = crate::openai::testing::serve(200, answer, vec![]).await;
        let models = Arc::new(Models::for_tests(
            "http://127.0.0.1:9",
            HashMap::from([("openai".to_owned(), base)]),
            &dir,
        ));
        let key = ["sk-", "proj-", &"Zx9".repeat(12)].concat();
        models.keys.set("openai", &key).unwrap();
        let worker = ClaudeWorker {
            exe: None,
            procs: Procs::default(),
            build_timeout: Duration::from_secs(5),
            review_timeout: Duration::from_secs(5),
            idle_timeout: Duration::from_secs(5),
            builds: Arc::new(crate::builds::Builds::new(dir.join("target"))),
            models: models.clone(),
        };
        // Paid by use: refused while the owner has set no monthly limit.
        let model = "openai:gpt-5";
        let ask = |text_only| AgentCall {
            text_only,
            ..call(Path::new("claude"), &dir, model, "")
        };
        let refused = run_agent(&models, ask(true)).await.unwrap_err().text();
        assert!(refused.contains("paying is off"), "{refused}");
        assert!(seen.lock().unwrap().is_empty(), "nothing was sent");
        models.money.lock().unwrap().month_cap_usd = 5.0;
        let out = worker
            .remember(RememberInput {
                task: crate::work::Task {
                    id: 7,
                    title: "Button".into(),
                    ..Default::default()
                },
                cwd: dir.clone(),
                model: "openai:gpt-5".into(),
                effort: "high".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(out.lessons.len(), 1);
        assert_eq!(
            (out.lessons[0].text.as_str(), out.lessons[0].area.as_str()),
            ("Build the button.", "interface")
        );
        assert!(out.reply.cost_usd > 0.0);
        let (auth, body) = seen.lock().unwrap()[0].clone();
        assert_eq!(auth, format!("Bearer {key}"));
        assert_eq!(body["model"], "gpt-5");
        assert!(
            body["messages"][1]["content"]
                .as_str()
                .unwrap()
                .contains("Button")
        );
        assert!(body["response_format"]["json_schema"]["schema"].is_object());
        let log = std::fs::read_to_string(dir.join("logs/agents/t7.log")).unwrap();
        assert!(log.contains("Build the button.") && !log.contains(&key));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A source of vetoes that answers the same for every scope.
    struct Fixed(Result<Vec<crate::vigia::Veto>, String>);

    impl VetoSource for Fixed {
        fn vetoes(
            &self,
            _: Scope,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<crate::vigia::Veto>, String>> + Send + '_>>
        {
            Box::pin(async move { self.0.clone() })
        }
    }

    fn model_veto(model: &str) -> crate::vigia::Veto {
        crate::vigia::Veto {
            kind: crate::vigia::VetoKind::Model,
            value: model.into(),
            note: String::new(),
        }
    }

    #[tokio::test]
    async fn a_vetoed_model_never_starts_a_process_and_another_one_does() {
        let dir = crate::db::tests::temp_dir("runner-vetoed");
        let exe = fake_claude(&dir.join("bin"));
        let models = Models::for_tests("http://127.0.0.1:9", HashMap::new(), &dir);
        models.set_veto_source(Arc::new(Fixed(Ok(vec![model_veto("claude:Sonnet")]))));
        let refused = run_agent(&models, call(&exe, &dir, "sonnet", "high")).await;
        assert_eq!(
            refused,
            Err(CallError::Failed(
                "model sonnet is vetoed by the owner".into()
            ))
        );
        assert!(args(&dir.join("bin")).is_empty(), "no process was started");
        run_agent(&models, call(&exe, &dir, "opus", "high"))
            .await
            .unwrap();
        assert_eq!(args(&dir.join("bin")).len(), 1, "an allowed model runs");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn vetoes_that_cannot_be_read_stop_the_call_instead_of_letting_it_through() {
        let dir = crate::db::tests::temp_dir("runner-vetoes-unread");
        let exe = fake_claude(&dir.join("bin"));
        let models = Models::for_tests("http://127.0.0.1:9", HashMap::new(), &dir);
        models.set_veto_source(Arc::new(Fixed(Err("disk is gone".into()))));
        let refused = run_agent(&models, call(&exe, &dir, "opus", "high")).await;
        assert!(
            matches!(&refused, Err(CallError::Failed(t)) if t.contains("cannot be read") && t.contains("disk is gone")),
            "{refused:?}"
        );
        assert!(args(&dir.join("bin")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_role_set_to_a_vetoed_model_gets_a_failed_call_and_no_process() {
        use crate::pipeline::RememberInput;
        use crate::pipeline::{ClaudeWorker, Worker};
        let dir = crate::db::tests::temp_dir("runner-role-vetoed");
        let exe = fake_claude(&dir.join("bin"));
        let models = Arc::new(Models::for_tests(
            "http://127.0.0.1:9",
            HashMap::new(),
            &dir,
        ));
        models.set_veto_source(Arc::new(Fixed(Ok(vec![model_veto("sonnet")]))));
        let worker = ClaudeWorker {
            exe: Some(exe),
            procs: Procs::default(),
            build_timeout: Duration::from_secs(5),
            review_timeout: Duration::from_secs(5),
            idle_timeout: Duration::from_secs(5),
            builds: Arc::new(crate::builds::Builds::new(dir.join("target"))),
            models,
        };
        let out = worker
            .remember(RememberInput {
                task: crate::work::Task {
                    id: 7,
                    title: "Button".into(),
                    ..Default::default()
                },
                cwd: dir.clone(),
                model: "sonnet".into(),
                effort: "high".into(),
                ..Default::default()
            })
            .await;
        assert!(
            matches!(&out, Err(CallError::Failed(t)) if t.contains("is vetoed by the owner")),
            "{:?}",
            out.map(|o| o.lessons)
        );
        assert!(args(&dir.join("bin")).is_empty(), "no process was started");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
