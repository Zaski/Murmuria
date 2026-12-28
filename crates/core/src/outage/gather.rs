//! What [`super::route`] is asked about one call, gathered from the world, and what the call runs on then. Every role
//! that follows `usage.when_out` asks [`plan`] before its call; a call on extra usage runs on its own model and the
//! runner's [`super::extra::admit`] takes the grant, so the policy is checked once, where the call starts.

use serde_json::Value;

use super::{Cause, ExtraState, Grant, LocalCandidate, OtherCandidate, Out, Pick, Snapshot, Way};
use crate::api::{AppState, Store};
use crate::db::now_ms;
use crate::ollama::Readiness;
use crate::providers::{self, Cost};
use crate::usage::{EXTRA_NOT_ALLOWED, Over, ProviderLimit};

/// The setting with the roles that follow `usage.when_out` for their own calls.
pub const ROLES_KEY: &str = "usage.when_out_roles";

/// One call about to start: its project, its role as `usage.when_out_roles` spells it, the model it is set to run on
/// and whether it runs with tools.
#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    pub project: i64,
    pub role: &'a str,
    pub model: &'a str,
    pub tools: bool,
}

/// The model a call runs on, with the note its run is recorded with: empty when it runs as set, else
/// `outage|<way>|<from>|<to>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Seat {
    pub model: String,
    pub note: String,
}

impl Seat {
    /// `model` as set, with no note.
    pub fn on(model: &str) -> Seat {
        Seat {
            model: model.to_owned(),
            note: String::new(),
        }
    }

    /// Whether the call left its own model.
    pub fn moved(&self) -> bool {
        !self.note.is_empty()
    }

    /// The effort to run with on this seat's model.
    pub fn effort(&self, effort: &str) -> String {
        providers::effort_for(&self.model, effort)
    }

    /// `note` with this seat's note before it, when it has one.
    pub fn noted(&self, note: &str) -> String {
        joined(&self.note, note)
    }
}

/// A run's `note` with the `outage` note of its seat before it, when it has one.
pub fn joined(outage: &str, note: &str) -> String {
    match (outage.is_empty(), note.is_empty()) {
        (true, _) => note.to_owned(),
        (false, true) => outage.to_owned(),
        (false, false) => format!("{outage}; {note}"),
    }
}

/// What to do with a call.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    Run(Seat),
    /// Its model's provider is out and nothing else may run it: it waits for what holds it.
    Wait(Held),
}

/// What holds a call's provider.
#[derive(Debug, Clone, PartialEq)]
pub enum Held {
    /// The provider's own limit.
    Limit(ProviderLimit),
    /// The project's cap, which only Claude's calls meet.
    Cap(Over),
}

impl Held {
    /// What [`super::route`] is told of it. No extra usage crosses a cap.
    fn out(&self) -> Out {
        match self {
            Held::Limit(l) => Out {
                provider: l.provider.clone(),
                until: Some(l.until),
                why: Cause::Limit,
                overage_possible: l.text == EXTRA_NOT_ALLOWED,
            },
            Held::Cap(over) => Out {
                provider: "claude".to_owned(),
                until: over.resumes_at,
                why: Cause::Cap,
                overage_possible: false,
            },
        }
    }

    /// Since when it holds, for the skips a task keeps once: since the limit began, or, for a cap, which keeps no
    /// start, over the cap's window.
    fn since(&self, now: i64) -> i64 {
        match self {
            Held::Limit(l) => l.since,
            Held::Cap(over) => now - crate::usage::span_ms(over.window),
        }
    }
}

/// What holds a call on `provider`, which has `limit`: the project's cap first, which Claude's calls alone meet and no
/// extra usage crosses, else the limit. `over` is the cap as checked already; None checks it here, by `all`.
async fn held<S: Store>(
    st: &AppState<S>,
    project: i64,
    provider: &str,
    limit: Option<ProviderLimit>,
    over: Option<Option<&Over>>,
    all: &[crate::settings::Effective],
) -> Option<Held> {
    if provider == "claude" {
        let over = match over {
            Some(over) => over.cloned(),
            None => crate::usage::check_in(st, project, now_ms(), all).await,
        };
        if let Some(over) = over {
            return Some(Held::Cap(over));
        }
    }
    limit.map(Held::Limit)
}

/// The effective setting `key` of a project.
fn value(all: &[crate::settings::Effective], key: &str) -> Value {
    crate::pipeline::setting(all, key)
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The ways `usage.when_out` lists, in order.
fn ways(all: &[crate::settings::Effective]) -> Vec<Way> {
    strings(&value(all, super::extra::WHEN_OUT_KEY))
        .iter()
        .filter_map(|w| Way::parse(w))
        .collect()
}

/// Whether each local model is ready, asked of Ollama the first time a call needs it and kept as long as this lives:
/// one call's route keeps it for that call, the scheduler for a whole pass, so Ollama is asked once however many
/// projects the pass looks at.
#[derive(Default)]
pub struct LocalReadiness(tokio::sync::OnceCell<Vec<(&'static str, bool)>>);

impl LocalReadiness {
    /// Whether the local model `id` is ready: Ollama is up and the model is pulled.
    async fn ready<S: Store>(&self, st: &AppState<S>, id: &str) -> bool {
        let all = self
            .0
            .get_or_init(|| async {
                let mut all = Vec::new();
                for m in providers::models_of("ollama") {
                    let ready = st.models.ollama.readiness(m.id).await;
                    all.push((m.id, matches!(ready, Readiness::Ready { .. })));
                }
                all
            })
            .await;
        all.iter().any(|(m, ready)| *m == id && *ready)
    }
}

/// What `call` faces now that its provider is `out`: the local models and the other providers' models it could move
/// to, and the project's extra usage. Only a role that follows `usage.when_out` gets candidates, and local models only
/// when `usage.when_out` lists them, so Ollama is not asked for a call that could never move to one.
async fn snapshot<S: Store>(
    st: &AppState<S>,
    call: Call<'_>,
    out: Out,
    all: &[crate::settings::Effective],
    locals: &LocalReadiness,
) -> Snapshot {
    let role_follows = strings(&value(all, ROLES_KEY))
        .iter()
        .any(|r| r == call.role);
    let mut s = Snapshot {
        out: Some(out),
        role_follows,
        needs_tools: call.tools,
        unrestricted: false,
        locals: Vec::new(),
        local_pick: value(all, "usage.local_model")
            .as_str()
            .filter(|m| *m != "auto")
            .map(str::to_owned),
        others: Vec::new(),
        extra: ExtraState {
            grant: Grant::None,
            account_overage: false,
            money_refuses: None,
            cap_usd: 0.0,
            reservation_usd: 0.0,
            extra_call_running: false,
        },
    };
    if !role_follows {
        return s;
    }
    let capped = s.out.as_ref().is_some_and(|o| o.why == Cause::Cap);
    let vetoes = crate::vigia::vetoes(&value(all, "vigia.vetoes"));
    // A model the owner left out of the ones in use is no way out, unless they chose that very one for it.
    let left_out = strings(&value(all, "models.outside_plan"));
    let local_listed = ways(all).contains(&Way::Local);
    for m in providers::models_of("ollama").filter(|_| local_listed) {
        if left_out.iter().any(|r| r == m.model_ref) && s.local_pick.as_deref() != Some(m.model_ref)
        {
            continue;
        }
        s.locals.push(LocalCandidate {
            model_ref: m.model_ref.to_owned(),
            ready: locals.ready(st, m.id).await,
            restricted: m.restricted,
            tier: m.tier,
            vetoed: crate::vigia::model_vetoed(m.model_ref, &vetoes),
        });
    }
    let money = st
        .models
        .money
        .lock()
        .map(|m| *m)
        .unwrap_or_default()
        .refuses();
    let now = now_ms();
    for r in strings(&value(all, "usage.other_models")) {
        let Some((p, Some(m))) = providers::resolve(&r) else {
            continue;
        };
        s.others.push(OtherCandidate {
            model_ref: m.model_ref.to_owned(),
            connected: st.models.keys.get(p.id).is_some(),
            limited: crate::usage::active(&st.limits, p.id, now).is_some(),
            tools: m.tools,
            paid_by_use: matches!(m.cost, Cost::Metered { .. }),
            vetoed: crate::vigia::model_vetoed(m.model_ref, &vetoes),
            money_refuses: money.clone(),
        });
    }
    // Under a cap extra usage is no way out at all, so where it stands is not read.
    if !capped {
        let cap = super::extra::cap_in(all);
        match super::extra::standing(st, call.project, Some(call.role), cap).await {
            Ok((_, extra)) => s.extra = extra,
            Err(why) => crate::steps::note(format!("project {}: {why}", call.project)),
        }
    }
    s
}

/// What `call` runs on now. Its model's provider has usage: as set. Out of it, by the provider's limit or, on Claude, by
/// the project's cap, a role that `usage.when_out_roles` lists goes the first way `usage.when_out` allows: on a local
/// model or another provider's, or, for a limit, on its own model under the project's armed extra usage; when none
/// applies, and for every role the list leaves out, it waits.
pub async fn plan<S: Store>(st: &AppState<S>, call: Call<'_>) -> Plan {
    routed(st, call).await.0
}

/// The task event that keeps a way a call could not go.
pub const SKIP_EVENT: &str = "outage_skip";

/// [`plan`] for the call of task `task`, which also keeps in the task's events each way `usage.when_out` lists that
/// the call could not go, as [`SKIP_EVENT`] with `<way>|<reason>`. Each skip is written once per task and limit: one
/// the task's history already holds since its provider went out (over the cap's window, for a cap) is not written again, however many pauses and
/// resumes came between, so a task that keeps meeting the same limit says so once.
pub async fn plan_for_task<S: Store>(st: &AppState<S>, call: Call<'_>, task: i64) -> Plan {
    let (plan, skipped) = routed(st, call).await;
    let Some((since, skipped)) = skipped.filter(|(_, s)| !s.is_empty()) else {
        return plan;
    };
    let events = st.store.task_events(task).await.unwrap_or_default();
    let kept: Vec<&str> = events
        .iter()
        .filter(|e| e.kind == SKIP_EVENT && e.created_at >= since)
        .map(|e| e.note.as_str())
        .collect();
    for (way, why) in skipped {
        let note = format!("{}|{why}", way.as_str());
        if !kept.contains(&note.as_str())
            && let Err(e) = st.store.add_task_event(task, SKIP_EVENT, &note).await
        {
            crate::steps::note(format!("task {task}: skipped way not kept: {e}"));
        }
    }
    plan
}

/// [`plan`], with since when the call's provider is out and the ways `usage.when_out` lists that the call could not go
/// and why: none while its provider has usage, and no way for a role that does not follow it.
async fn routed<S: Store>(
    st: &AppState<S>,
    call: Call<'_>,
) -> (Plan, Option<(i64, Vec<(Way, String)>)>) {
    let now = now_ms();
    let (provider, _) = providers::run_identity(call.model);
    let limit = crate::usage::active(&st.limits, &provider, now);
    // Only Claude's calls meet a cap: another provider's with usage runs as set, with nothing read.
    if limit.is_none() && provider != "claude" {
        return (Plan::Run(Seat::on(call.model)), None);
    }
    let global = st.store.settings(None).await.unwrap_or_default();
    let own = st
        .store
        .settings(Some(call.project))
        .await
        .unwrap_or_default();
    let all = crate::settings::effective(&global, &own);
    let Some(held) = held(st, call.project, &provider, limit, None, &all).await else {
        return (Plan::Run(Seat::on(call.model)), None);
    };
    let since = held.since(now);
    let (route, _) = meet(st, call, held.out(), &all, &LocalReadiness::default()).await;
    for (way, why) in &route.skipped {
        crate::steps::note(format!(
            "project {}: a {} call does not go {}: {why}",
            call.project,
            call.role,
            way.as_str()
        ));
    }
    match &route.pick {
        Pick::Move { model, .. } => crate::steps::note(format!(
            "project {}: {}, a {} call moves from {} to {model}",
            call.project,
            match &held {
                Held::Limit(_) => format!("{provider} is out"),
                Held::Cap(over) => format!("the {} cap holds Claude", over.window.as_str()),
            },
            call.role,
            call.model
        )),
        Pick::AskExtra => {
            if let Err(e) = super::extra::ask(st, call.project).await {
                crate::steps::note(format!(
                    "project {}: extra usage not asked: {e}",
                    call.project
                ));
            }
        }
        _ => {}
    }
    let plan = match seat_by(&route.pick, call) {
        Some(seat) => Plan::Run(seat),
        None => Plan::Wait(held),
    };
    (plan, Some((since, route.skipped)))
}

/// The seat `call` runs on by `pick`; None when it waits. The one rule of which picks run a call, for [`routed`] and
/// [`work_may_start`] alike.
fn seat_by(pick: &Pick, call: Call<'_>) -> Option<Seat> {
    let to = |way: Way, model: &str| Seat {
        model: model.to_owned(),
        note: format!("outage|{}|{}|{model}", way.as_str(), call.model),
    };
    match pick {
        Pick::Stay => Some(Seat::on(call.model)),
        Pick::Move { way, model } => Some(to(*way, model)),
        // The runner's gate takes the grant when the call starts.
        Pick::Extra { .. } => Some(to(Way::Extra, call.model)),
        Pick::AskExtra | Pick::AwaitExtra | Pick::Wait { .. } => None,
    }
}

/// Where `call` goes while its provider is `out`, by the project's effective settings `all`: the route
/// `usage.when_out` takes, with the ways it skipped only for a role that follows it, and whether the role follows it.
/// Nothing is asked, kept or noted here: [`routed`] does that for a call that starts.
async fn meet<S: Store>(
    st: &AppState<S>,
    call: Call<'_>,
    out: Out,
    all: &[crate::settings::Effective],
    locals: &LocalReadiness,
) -> (super::Route, bool) {
    let snap = snapshot(st, call, out, all, locals).await;
    let mut route = super::route(&ways(all), &snap);
    if !snap.role_follows {
        route.skipped.clear();
    }
    (route, snap.role_follows)
}

/// While Claude is out by `claude` or `project` is over its cap (`over`), whether the scheduler may start the
/// project's work, by the route a starling's call on the project's `starling.model` takes ([`meet`], as [`plan`]
/// decides it): it may when nothing holds that call or it would run, and, for a limit, when the owner was never asked
/// for extra usage, since the work's first call asks them ([`routed`], [`super::extra::admit`]). Under the hold for
/// extra usage, a project whose starlings do not follow `usage.when_out` goes by its grant alone
/// ([`super::extra::may_go_on`]): its other roles' calls may still run on it. A cap lets nothing through on extra usage.
///
/// `global` holds the global settings and `locals` what Ollama said this pass; the project's own settings are read
/// once. It has no side effect: nothing is asked, kept or noted but a read that failed.
pub async fn work_may_start<S: Store>(
    st: &AppState<S>,
    project: i64,
    global: &[(String, Value)],
    claude: Option<&ProviderLimit>,
    over: Option<&Over>,
    locals: &LocalReadiness,
) -> bool {
    let own = match st.store.settings(Some(project)).await {
        Ok(own) => own,
        Err(e) => {
            crate::steps::note(format!("project {project}: settings not read: {e}"));
            return false;
        }
    };
    let all = crate::settings::effective(global, &own);
    let model = value(&all, "starling.model")
        .as_str()
        .unwrap_or("sonnet")
        .to_owned();
    let call = Call {
        project,
        role: "starling",
        model: &model,
        tools: true,
    };
    let (provider, _) = providers::run_identity(&model);
    let limit = crate::usage::active(&st.limits, &provider, now_ms());
    let Some(held) = held(st, project, &provider, limit, Some(over), &all).await else {
        return true;
    };
    let (route, follows) = meet(st, call, held.out(), &all, locals).await;
    if seat_by(&route.pick, call).is_some() || route.pick == Pick::AskExtra {
        return true;
    }
    // A starling that follows met the project's extra usage in its route already.
    matches!(held, Held::Limit(_))
        && !follows
        && claude.is_some_and(|c| c.text == EXTRA_NOT_ALLOWED)
        && super::extra::may_go_on(st, project, super::extra::cap_in(&all)).await
}

/// What a call that never checked the limit before it starts runs on: [`plan`]'s seat, or its own model when a limit
/// holds it, so the call starts as before and its runner answers the limit. A cap that holds it is the error: the call
/// must not start, as nothing else would stop it before it spends past the cap.
pub async fn seat<S: Store>(st: &AppState<S>, call: Call<'_>) -> Result<Seat, Over> {
    match plan(st, call).await {
        Plan::Run(seat) => Ok(seat),
        Plan::Wait(Held::Limit(_)) => Ok(Seat::on(call.model)),
        Plan::Wait(Held::Cap(over)) => Err(over),
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::Arc;

    use serde_json::json;

    use crate::api::Store;
    use crate::ollama::testing::{Mock, serve};
    use crate::runner::Models;

    /// The local model the tests move to.
    pub(crate) const LOCAL: &str = "ollama:qwen3.8:27b";

    /// Models whose Ollama is up with [`LOCAL`] pulled.
    pub(crate) async fn local_ready(dir: &Path) -> Arc<Models> {
        let url = serve(Mock {
            version: "0.40.25".into(),
            pulled: vec!["qwen3.8:27b".into()],
            ..Default::default()
        })
        .await;
        Arc::new(Models::for_tests(&url, HashMap::new(), dir))
    }

    /// In project `p`, `roles` follow `usage.when_out`, which lists `ways`, with [`LOCAL`] as the local model.
    pub(crate) async fn follow<S: Store>(store: &S, p: i64, roles: &[&str], ways: &[&str]) {
        for (key, value) in [
            (super::ROLES_KEY, json!(roles)),
            (super::super::extra::WHEN_OUT_KEY, json!(ways)),
            ("usage.local_model", json!(LOCAL)),
        ] {
            store.set_setting(Some(p), key, Some(&value)).await.unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::WorkStore;
    use serde_json::json;

    /// A lead that is not installed: nothing here needs it.
    struct Quiet;
    impl crate::lead::Lead for Quiet {
        fn answer(&self, _: crate::lead::LeadInput) -> crate::lead::LeadFuture<'_> {
            Box::pin(async { Err(crate::lead::LeadError::NotInstalled) })
        }
    }

    #[tokio::test]
    async fn a_local_model_left_out_of_use_takes_no_call_unless_the_owner_chose_it() {
        let (db, dir) = crate::db::tests::store("outage-left-out").await;
        let st = AppState::new(db.clone(), std::sync::Arc::new(Quiet))
            .with_models(testing::local_ready(&dir).await);
        let p: i64 = sqlx::query_scalar(
            "INSERT INTO projects(name, created_at, updated_at) VALUES ('Faro', 0, 0) RETURNING id",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        testing::follow(&db, p, &["lead"], &["local"]).await;
        st.limits
            .lock()
            .unwrap()
            .insert("claude".into(), crate::usage::claude_limit(now_ms(), true));
        let call = Call {
            project: p,
            role: "lead",
            model: "sonnet",
            tools: true,
        };
        for (pick, left_out, moves) in [
            ("auto", json!([]), true),
            ("auto", json!([testing::LOCAL]), false),
            (testing::LOCAL, json!([testing::LOCAL]), true),
        ] {
            for (key, v) in [
                ("usage.local_model", json!(pick)),
                ("models.outside_plan", left_out.clone()),
            ] {
                db.set_setting(Some(p), key, Some(&v)).await.unwrap();
            }
            let moved = matches!(plan(&st, call).await, Plan::Run(s) if s.model == testing::LOCAL);
            assert_eq!(moved, moves, "{pick}, left out {left_out}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn notes_join_with_the_outage_note_first() {
        assert_eq!(joined("", "done"), "done");
        assert_eq!(joined("outage|local|a|b", ""), "outage|local|a|b");
        assert_eq!(joined("outage|local|a|b", "done"), "outage|local|a|b; done");
    }
}
