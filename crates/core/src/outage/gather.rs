//! What [`super::route`] is asked about one call, gathered from the world, and what the call runs on then. Every role
//! that follows `usage.when_out` asks [`plan`] before its call; a call on extra usage runs on its own model and the
//! runner's [`super::extra::admit`] takes the grant, so the policy is checked once, where the call starts.

use serde_json::Value;

use super::{Cause, ExtraState, Grant, LocalCandidate, OtherCandidate, Out, Pick, Snapshot, Way};
use crate::api::{AppState, Store};
use crate::db::now_ms;
use crate::ollama::Readiness;
use crate::providers::{self, Cost};
use crate::usage::{EXTRA_NOT_ALLOWED, ProviderLimit};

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
    /// Its model's provider is out and nothing else may run it: it waits for the limit as before.
    Wait(ProviderLimit),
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

/// What `call` faces now that its provider is `out`: the local models and the other providers' models it could move
/// to, and the project's extra usage. Only a role that follows `usage.when_out` gets candidates.
pub async fn snapshot<S: Store>(
    st: &AppState<S>,
    call: Call<'_>,
    out: Out,
    all: &[crate::settings::Effective],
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
    let vetoes = crate::vigia::vetoes(&value(all, "vigia.vetoes"));
    // A model the owner left out of the ones in use is no way out, unless they chose that very one for it.
    let left_out = strings(&value(all, "models.outside_plan"));
    for m in providers::models_of("ollama") {
        if left_out.iter().any(|r| r == m.model_ref) && s.local_pick.as_deref() != Some(m.model_ref)
        {
            continue;
        }
        s.locals.push(LocalCandidate {
            model_ref: m.model_ref.to_owned(),
            ready: matches!(
                st.models.ollama.readiness(m.id).await,
                Readiness::Ready { .. }
            ),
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
    match super::extra::standing(st, call.project, Some(call.role)).await {
        Ok((_, extra)) => s.extra = extra,
        Err(why) => crate::steps::note(format!("project {}: {why}", call.project)),
    }
    s
}

/// What `call` runs on now. Its model's provider has usage: as set. Out of it, a role that `usage.when_out_roles`
/// lists goes the first way `usage.when_out` allows: on a local model or another provider's, or on its own model under
/// the project's armed extra usage; when none applies, and for every role the list leaves out, it waits.
pub async fn plan<S: Store>(st: &AppState<S>, call: Call<'_>) -> Plan {
    let (provider, _) = providers::run_identity(call.model);
    let Some(limit) = crate::usage::active(&st.limits, &provider, now_ms()) else {
        return Plan::Run(Seat::on(call.model));
    };
    let global = st.store.settings(None).await.unwrap_or_default();
    let own = st
        .store
        .settings(Some(call.project))
        .await
        .unwrap_or_default();
    let all = crate::settings::effective(&global, &own);
    let out = Out {
        provider: provider.clone(),
        until: Some(limit.until),
        why: Cause::Limit,
        overage_possible: limit.text == EXTRA_NOT_ALLOWED,
    };
    let snap = snapshot(st, call, out, &all).await;
    let follows = snap.role_follows;
    let route = super::route(&ways(&all), &snap);
    if follows {
        for (way, why) in &route.skipped {
            crate::steps::note(format!(
                "project {}: a {} call does not go {}: {why}",
                call.project,
                call.role,
                way.as_str()
            ));
        }
    }
    let to = |way: Way, model: &str| {
        Plan::Run(Seat {
            model: model.to_owned(),
            note: format!("outage|{}|{}|{model}", way.as_str(), call.model),
        })
    };
    match route.pick {
        Pick::Stay => Plan::Run(Seat::on(call.model)),
        Pick::Move { way, model } => {
            crate::steps::note(format!(
                "project {}: {provider} is out, a {} call moves from {} to {model}",
                call.project, call.role, call.model
            ));
            to(way, &model)
        }
        // The runner's gate takes the grant when the call starts.
        Pick::Extra { .. } => to(Way::Extra, call.model),
        Pick::AskExtra => {
            if let Err(e) = super::extra::ask(st, call.project).await {
                crate::steps::note(format!(
                    "project {}: extra usage not asked: {e}",
                    call.project
                ));
            }
            Plan::Wait(limit)
        }
        Pick::Wait { .. } | Pick::AwaitExtra => Plan::Wait(limit),
    }
}

/// What a call that never checked the limit before it starts runs on: [`plan`]'s seat, or its own model when it would
/// wait, so the call starts as before and its runner answers the limit.
pub async fn seat<S: Store>(st: &AppState<S>, call: Call<'_>) -> Seat {
    match plan(st, call).await {
        Plan::Run(seat) => seat,
        Plan::Wait(_) => Seat::on(call.model),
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
