//! Paid extra usage of a project: Claude calls that go on past the plan, charged by use. It starts only after the
//! owner's two yeses (a question and its confirmation), a no to either takes it back at any time, it never spends more
//! than the project's `usage.extra_cap_usd` nor the monthly limit of real money, and it ends when the plan's window
//! starts again: the next time usage runs out the owner is asked again. The database side is in [`super::store`];
//! the rules that need no database are the pure functions here.

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::store::{ExtraGrant, Shift};
use super::{Cause, ExtraState, Grant, Out, Pick, Way};
use crate::api::{AppState, Store};
use crate::db::now_ms;
use crate::money::Money;
use crate::runner::{Admission, ClaudeGate, ExtraTicket, Scope};
use crate::usage::EXTRA_NOT_ALLOWED;
use crate::work::{Decision, EXTRA_ASKER, NewDecision, NewOption};

/// The setting with the most one grant may spend.
pub const CAP_KEY: &str = "usage.extra_cap_usd";
/// The setting with the ways to go on when usage runs out: extra usage is one only when it lists `extra`.
pub const WHEN_OUT_KEY: &str = "usage.when_out";
/// What one call holds back at the least before it runs, in US dollars, when the role's last runs cost less.
pub const RESERVATION_FLOOR_USD: f64 = 0.50;
/// How many of the role's last runs say what one call may cost.
pub const RESERVATION_RUNS: i64 = 20;
/// The notice that tells the owner a question about extra usage is waiting.
pub const ASK_NOTICE: &str = "extra_ask";

/// How long a call on extra usage that ended keeps its project's slot when its run is not recorded.
pub const SETTLE_MS: i64 = 30_000;

/// Projects with a call on extra usage: one at a time, since its cost is known only once its run is recorded. None
/// while it runs; when it ended, once it ended.
pub type Running = Arc<Mutex<HashMap<i64, Option<i64>>>>;

/// Whether the project's slot is taken at `now`: a call on extra usage runs, or ended less than [`SETTLE_MS`] ago and
/// its run is not recorded yet. A slot that cannot be read is taken.
pub fn busy(running: &Running, project: i64, now: i64) -> bool {
    running.lock().map_or(true, |r| taken(r.get(&project), now))
}

fn taken(slot: Option<&Option<i64>>, now: i64) -> bool {
    match slot {
        None => false,
        Some(None) => true,
        Some(Some(ended)) => now - ended < SETTLE_MS,
    }
}

/// A run of the project was recorded: what its call on extra usage spent is known, and the slot is free once it ended.
pub fn settled(running: &Running, project: i64) {
    if let Ok(mut r) = running.lock()
        && matches!(r.get(&project), Some(Some(_)))
    {
        r.remove(&project);
    }
}

/// An answer to one of the two questions, from the chosen option's effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    No,
    Yes,
    Confirm,
}

impl Answer {
    pub fn of(effect: &str) -> Option<Answer> {
        match effect {
            "extra_no" => Some(Answer::No),
            "extra_yes" => Some(Answer::Yes),
            "extra_confirm" => Some(Answer::Confirm),
            _ => None,
        }
    }
}

/// Which of a grant's two questions was answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    First,
    Second,
}

/// What an answer does to a grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Stay,
    Revoke,
    /// The first yes: the confirmation is asked (again).
    FirstYes,
    Arm,
}

/// What an answer does to a grant in `state`. A no, from anyone, takes back a grant that has not ended; a yes counts
/// only from the owner. A yes again after a no starts over at the first yes, so a new confirmation is needed:
/// `first_says_yes` is whether the first question stands at the owner's yes, which a confirmation after a no needs.
pub fn next(
    state: &str,
    question: Question,
    answer: Answer,
    by_owner: bool,
    first_says_yes: bool,
) -> Move {
    let open = matches!(state, "asked" | "first_yes" | "armed");
    match (question, answer) {
        _ if state == "ended" => Move::Stay,
        (_, Answer::No) if open => Move::Revoke,
        (_, Answer::No) => Move::Stay,
        _ if !by_owner => Move::Stay,
        (Question::First, Answer::Yes) if matches!(state, "asked" | "revoked") => Move::FirstYes,
        (Question::Second, Answer::Confirm) if state == "first_yes" && first_says_yes => Move::Arm,
        (Question::Second, Answer::Confirm) if state == "revoked" && first_says_yes => {
            Move::FirstYes
        }
        _ => Move::Stay,
    }
}

/// What one call of a role holds back before it runs: the most one of its last runs cost, at least the floor.
pub fn reservation(costliest: Option<f64>) -> f64 {
    costliest
        .filter(|c| c.is_finite())
        .unwrap_or(0.0)
        .max(RESERVATION_FLOOR_USD)
}

/// What a grant may still spend: under what the owner granted and the cap as it is now (lowered, it binds at once),
/// less what its runs were charged, and never more than this month's real money has left.
pub fn left_usd(granted: f64, cap_now: f64, spent: f64, money: &Money) -> f64 {
    (granted.min(cap_now) - spent)
        .min(money.left_usd())
        .max(0.0)
}

/// A grant as [`super::route`] sees it.
pub fn as_grant(grant: Option<&ExtraGrant>, left: f64) -> Grant {
    match grant.map(|g| g.state.as_str()) {
        None | Some("ended") => Grant::None,
        Some("asked") => Grant::Asked,
        Some("first_yes") => Grant::FirstYes,
        Some("armed") => Grant::Armed { left_usd: left },
        Some(_) => Grant::Revoked,
    }
}

fn usd(v: f64) -> String {
    format!("{v:.2} $")
}

/// The first question: whether to buy extra usage for the project, up to `cap_usd`. The no comes first and is
/// recommended: money is spent only when the owner says so twice.
pub fn ask_decision(project: &str, cap_usd: f64, money: &Money) -> NewDecision {
    let cap = usd(cap_usd);
    let paid = usd(money.month_paid_usd);
    let month = usd(money.month_cap_usd);
    let left = usd(money.left_usd());
    NewDecision {
        title: format!("¿Comprar uso extra para {project} hasta {cap}?"),
        summary: format!(
            "Ingeniería pregunta: el plan de Claude se ha agotado; ¿sigue {project} pagando uso extra, hasta {cap}, o \
             espera a que el plan vuelva?"
        ),
        context: format!(
            "<p>Pregunta Ingeniería. <b>Por qué</b>: el plan de Claude de esta cuenta se ha agotado y Claude empezó a \
             cobrar uso extra, que se paga aparte. Sin tu permiso nada se cobra: el trabajo de {project} espera a que \
             el plan empiece de nuevo. <b>Qué mejora</b>: con uso extra el trabajo sigue ya, sin esperar, y nunca \
             cuesta más del tope que fijaste.</p>\
             <div class=\"grid\">\
             <div class=\"card\"><h4>Tope de este proyecto</h4><p><b>{cap}</b></p></div>\
             <div class=\"card\"><h4>Pagado este mes</h4><p><b>{paid}</b> de {month}</p></div>\
             <div class=\"card\"><h4>Límite mensual</h4><p><b>{month}</b>, quedan {left}</p></div>\
             </div>\
             <div class=\"callout warn\">Hacen falta dos síes: después de este te pediremos que lo confirmes. Un no, \
             en cualquier momento, lo para. Cuando el plan empiece de nuevo, el permiso termina y se vuelve a \
             preguntar la próxima vez.</div>"
        ),
        kind: "cost".into(),
        asked_by: EXTRA_ASKER.into(),
        recommendation: "Esperar no cuesta nada: el plan vuelve solo y el trabajo sigue entonces.".into(),
        options: vec![
            NewOption {
                label: "No, seguir con lo siguiente".into(),
                summary: "No se compra uso extra; el trabajo espera al plan.".into(),
                body: "<p>Nada se cobra. El trabajo de Claude sigue cuando el plan empiece de nuevo, o en otro \
                       modelo si lo tienes configurado.</p>"
                    .into(),
                pros: "No cuesta nada; el plan vuelve solo".into(),
                cons: "El trabajo de Claude espera".into(),
                recommended: true,
                effect: "extra_no".into(),
                ..Default::default()
            },
            NewOption {
                label: format!("Sí, comprar uso extra hasta {cap}"),
                summary: format!("El trabajo sigue pagando uso extra, como mucho {cap}."),
                body: format!(
                    "<p>Después te pediremos que lo confirmes. Nunca se gasta más de <b>{cap}</b> en {project} ni \
                     más de lo que queda del límite mensual ({left}).</p>"
                ),
                pros: "El trabajo sigue sin esperar; nunca pasa del tope".into(),
                cons: format!("Cuesta dinero, hasta {cap}"),
                effect: "extra_yes".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

/// The second question, after the first yes: the confirmation. A new round of `previous` when the owner says yes again
/// after a no, so the earlier confirmation cannot arm the grant.
pub fn confirm_decision(project: &str, cap_usd: f64, previous: Option<i64>) -> NewDecision {
    let cap = usd(cap_usd);
    NewDecision {
        title: format!("Confírmalo: uso extra hasta {cap} en {project}"),
        summary: format!(
            "Ingeniería pide tu segundo sí antes de gastar dinero: uso extra de Claude en {project}, como mucho {cap}."
        ),
        context: format!(
            "<p>Pregunta Ingeniería. <b>Por qué</b>: dijiste que sí a comprar uso extra; nada se cobra hasta que lo \
             confirmes. <b>Qué mejora</b>: el trabajo de {project} sigue sin esperar al plan.</p>\
             <div class=\"grid\"><div class=\"card\"><h4>Tope</h4><p><b>{cap}</b></p></div></div>\
             <div class=\"callout warn\">Puedes cambiar de idea cuando quieras: un no lo para en ese momento.</div>"
        ),
        kind: "cost".into(),
        asked_by: EXTRA_ASKER.into(),
        recommendation: "Si no estás seguro, no: esperar al plan no cuesta nada.".into(),
        iterates: previous,
        options: vec![
            NewOption {
                label: "No, seguir con lo siguiente".into(),
                summary: "No se compra uso extra.".into(),
                pros: "No cuesta nada".into(),
                cons: "El trabajo de Claude espera al plan".into(),
                recommended: true,
                effect: "extra_no".into(),
                ..Default::default()
            },
            NewOption {
                label: format!("Sí, confirmo hasta {cap}"),
                summary: format!("El uso extra empieza ya, como mucho {cap}."),
                pros: "El trabajo sigue ya".into(),
                cons: format!("Cuesta dinero, hasta {cap}"),
                effect: "extra_confirm".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

/// `usage.extra_cap_usd` for the project as it is now: 0 when it cannot be read, and when the project's
/// `usage.when_out` does not list `extra` (the owner did not choose paying as a way to go on).
async fn cap_now<S: Store>(st: &AppState<S>, project: i64) -> Result<f64, sqlx::Error> {
    let global = st.store.settings(None).await?;
    let own = st.store.settings(Some(project)).await?;
    Ok(cap_in(&crate::settings::effective(&global, &own)))
}

/// [`cap_now`] from a project's effective settings `all`, already read.
pub(super) fn cap_in(all: &[crate::settings::Effective]) -> f64 {
    let value = |key: &str| all.iter().find(|e| e.key == key).map(|e| &e.value);
    let listed = value(WHEN_OUT_KEY)
        .and_then(|v| v.as_array())
        .is_some_and(|ways| ways.iter().any(|w| w.as_str() == Some(Way::Extra.as_str())));
    if listed {
        value(CAP_KEY).and_then(|v| v.as_f64()).unwrap_or(0.0)
    } else {
        0.0
    }
}

async fn project_name<S: Store>(st: &AppState<S>, project: i64) -> String {
    match st.store.project(project).await {
        Ok(Some(p)) => p.name,
        _ => format!("el proyecto {project}"),
    }
}

/// Ask the owner whether the project may buy extra usage, up to the cap as it is now: the grant starts asked, with its
/// first question and a notice in the chat. None when the project already has a grant that has not ended, or its cap
/// is 0.
pub async fn ask<S: Store>(
    st: &AppState<S>,
    project: i64,
) -> Result<Option<ExtraGrant>, sqlx::Error> {
    let now = now_ms();
    let cap = cap_now(st, project).await?;
    if cap <= 0.0 {
        return Ok(None);
    }
    let money = crate::money::read(st, now).await?;
    let name = project_name(st, project).await;
    let Some(grant) = st
        .store
        .open_extra_grant(project, cap, ask_decision(&name, cap, &money), now)
        .await?
    else {
        return Ok(None);
    };
    let decision = grant.first_decision_id.unwrap_or_default();
    crate::pipeline::project_notice(
        st,
        project,
        ASK_NOTICE,
        format!("{ASK_NOTICE}|{decision}|{cap:.2}"),
        format!("extra_grant|{}", grant.id),
    )
    .await;
    crate::steps::note(format!(
        "project {project}: the owner is asked for extra usage up to {cap:.2} USD (grant {})",
        grant.id
    ));
    st.emit("decisions", project, json!({}));
    Ok(Some(grant))
}

/// Whether `d` stands at the owner's yes to the first question.
fn says_yes(d: &Decision) -> bool {
    d.state == "decided"
        && d.decided_by.as_deref() == Some("owner")
        && chosen_effect(d) == "extra_yes"
}

fn chosen_effect(d: &Decision) -> &str {
    d.options
        .iter()
        .find(|o| Some(o.id) == d.chosen)
        .map(|o| o.effect.as_str())
        .unwrap_or_default()
}

/// The owner (or anyone deciding for them) answered `d`: when it is one of a grant's two questions, the grant moves.
/// False when `d` is no question about extra usage; an earlier round of one moves nothing.
pub async fn owner_chose<S: Store>(st: &AppState<S>, d: &Decision) -> bool {
    let about_extra = d
        .options
        .iter()
        .any(|o| crate::work::EXTRA_EFFECTS.contains(&o.effect.as_str()));
    let grant = match st.store.extra_grant_of(d.id).await {
        Ok(Some(g)) => g,
        Ok(None) => return about_extra,
        Err(e) => {
            crate::steps::note(format!("decision {}: its extra usage not read: {e}", d.id));
            return about_extra;
        }
    };
    let Some(answer) = Answer::of(chosen_effect(d)) else {
        return true;
    };
    let question = if grant.second_decision_id == Some(d.id) {
        Question::Second
    } else if grant.first_decision_id == Some(d.id) {
        Question::First
    } else if answer == Answer::No {
        // An earlier round of the confirmation: its no still takes the grant back, its yes arms nothing.
        Question::Second
    } else {
        return true;
    };
    let first_says_yes = match (question, grant.first_decision_id) {
        (Question::First, _) => says_yes(d),
        (Question::Second, Some(first)) => {
            matches!(st.store.decision(first).await, Ok(Some(f)) if says_yes(&f))
        }
        (Question::Second, None) => false,
    };
    let by_owner = d.decided_by.as_deref() == Some("owner");
    let shift = match next(&grant.state, question, answer, by_owner, first_says_yes) {
        Move::Stay => return true,
        Move::Revoke => Shift::Revoke,
        Move::Arm => Shift::Arm,
        Move::FirstYes => Shift::FirstYes {
            second: Box::new(confirm_decision(
                &project_name(st, d.project_id).await,
                grant.cap_usd,
                grant.second_decision_id,
            )),
        },
    };
    match st
        .store
        .shift_extra_grant(grant.id, &grant.state, shift, now_ms())
        .await
    {
        Ok(Some(moved)) => {
            crate::steps::note(format!(
                "decision {}: extra usage grant {} went from {} to {}",
                d.id, grant.id, grant.state, moved.state
            ));
            if moved.state == "armed" {
                // The work that waited for the owner goes on now.
                crate::pipeline::release_on_limit(st, d.project_id, "claude", "extra_usage").await;
                st.pipeline.kick();
            }
            st.emit("decisions", d.project_id, json!({}));
            st.emit("usage", d.project_id, json!({}));
        }
        Ok(None) => crate::steps::note(format!(
            "decision {}: extra usage grant {} had moved already",
            d.id, grant.id
        )),
        Err(e) => crate::steps::note(format!(
            "decision {}: extra usage grant {} not moved: {e}",
            d.id, grant.id
        )),
    }
    true
}

/// The plan's window started again: every grant ends, so the next time usage runs out the owner is asked again.
pub async fn end_window<S: Store>(st: &AppState<S>, now: i64) {
    match st.store.end_extra_grants(now).await {
        Ok(projects) => {
            for project in projects {
                crate::steps::note(format!(
                    "project {project}: the plan started again, its extra usage ended"
                ));
                st.emit("usage", project, json!({}));
            }
        }
        Err(e) => crate::steps::note(format!("extra usage not ended: {e}")),
    }
}

/// A call that may run on extra usage now. While it lives no other extra call of its project starts; dropping it,
/// once the call's run is recorded with `extra_grant_id = grant`, frees its project.
#[derive(Debug)]
pub struct ExtraCall {
    pub grant: i64,
    /// What the grant may still spend: the call stops there ([`ExtraCall::budget_args`]).
    pub left_usd: f64,
    _slot: Slot,
}

impl ExtraCall {
    /// The CLI's arguments that keep the call under what the grant has left.
    pub fn budget_args(&self) -> Vec<String> {
        crate::claude::max_budget_args(self.left_usd)
    }
}

#[derive(Debug)]
struct Slot {
    running: Running,
    project: i64,
}

impl Drop for Slot {
    fn drop(&mut self) {
        // Still taken until its run is recorded (or for a while): what it spent is not counted yet.
        if let Ok(mut running) = self.running.lock() {
            running.insert(self.project, Some(now_ms()));
        }
    }
}

/// The outage extra usage answers: Claude began to charge it ([`EXTRA_NOT_ALLOWED`]).
fn held_out() -> Out {
    Out {
        provider: "claude".into(),
        until: None,
        why: Cause::Limit,
        overage_possible: true,
    }
}

/// Whether Claude is held now because it began to charge extra usage.
pub fn held<S: Store>(st: &AppState<S>) -> bool {
    hold(st).is_some()
}

/// The hold on Claude for extra usage in force now, if any.
fn hold<S: Store>(st: &AppState<S>) -> Option<crate::usage::ProviderLimit> {
    crate::usage::active(&st.limits, "claude", now_ms()).filter(|l| l.text == EXTRA_NOT_ALLOWED)
}

/// What [`super::route`] needs of the project's extra usage now, with its grant's id (0 without one), for the cap `cap`
/// ([`cap_now`]). One call of `role` holds back what the role's last runs cost; without a role, the least any call
/// holds back.
pub(super) async fn standing<S: Store>(
    st: &AppState<S>,
    project: i64,
    role: Option<&str>,
    cap: f64,
) -> Result<(i64, ExtraState), String> {
    let grant = st.store.extra_grant(project).await.map_err(unread)?;
    let money = crate::money::read(st, now_ms()).await.map_err(unread)?;
    let (id, left) = match &grant {
        Some(g) => {
            let spent = st.store.extra_spent(g.id).await.map_err(unread)?;
            (g.id, left_usd(g.cap_usd, cap, spent, &money))
        }
        None => (0, 0.0),
    };
    let costliest = match role {
        Some(role) => st
            .store
            .costliest_recent_run(project, role, RESERVATION_RUNS)
            .await
            .map_err(unread)?,
        None => None,
    };
    Ok((
        id,
        ExtraState {
            grant: as_grant(grant.as_ref(), left),
            // Only a call that was charged extra usage brings the hold this answers.
            account_overage: true,
            money_refuses: money.refuses(),
            cap_usd: cap,
            reservation_usd: reservation(costliest),
            extra_call_running: busy(&st.extra_running, project, now_ms()),
        },
    ))
}

/// What a failed read of the project's extra usage says.
fn unread(e: sqlx::Error) -> String {
    format!("extra usage not read: {e}")
}

/// [`standing`] for one call of `role`, with the project's cap as it is now.
async fn standing_now<S: Store>(
    st: &AppState<S>,
    project: i64,
    role: &str,
) -> Result<(i64, ExtraState), String> {
    let cap = cap_now(st, project).await.map_err(unread)?;
    standing(st, project, Some(role), cap).await
}

/// Takes the project's one slot. None when another call took it first: of two calls that both saw it free, one runs.
fn claim<S: Store>(st: &AppState<S>, project: i64, grant: i64, left_usd: f64) -> Option<ExtraCall> {
    let mut running = st.extra_running.lock().ok()?;
    if taken(running.get(&project), now_ms()) {
        return None;
    }
    running.insert(project, None);
    Some(ExtraCall {
        grant,
        left_usd,
        _slot: Slot {
            running: st.extra_running.clone(),
            project,
        },
    })
}

/// Whether a Claude call of `role` for `project` may start on extra usage while the plan is out: its grant is armed,
/// what it has left covers one call's reservation, the money rules allow it and no other extra call of the project is
/// running. The answer holds the project's one slot; the error says why not.
pub async fn may_start<S: Store>(
    st: &AppState<S>,
    project: i64,
    role: &str,
) -> Result<ExtraCall, String> {
    let (grant, state) = standing_now(st, project, role).await?;
    match super::extra(&held_out(), &state)? {
        Pick::Extra { left_usd } => claim(st, project, grant, left_usd)
            .ok_or_else(|| "a call on extra usage is already running".to_owned()),
        Pick::AskExtra => Err("the owner was not asked for extra usage".into()),
        _ => Err("the owner has not given both yeses to extra usage".into()),
    }
}

/// While Claude is held for extra usage, whether the project's work may start by its grant, for the cap `cap`
/// ([`cap_now`]): on an armed grant that still covers a call, or when the owner was never asked, since the work's first
/// call asks them ([`admit`]). Nothing is asked here.
pub(super) async fn may_go_on<S: Store>(st: &AppState<S>, project: i64, cap: f64) -> bool {
    match standing(st, project, None, cap).await {
        Ok((_, state)) => matches!(
            super::extra(&held_out(), &state),
            Ok(Pick::Extra { .. } | Pick::AskExtra)
        ),
        Err(why) => {
            crate::steps::note(format!("project {project}: {why}"));
            false
        }
    }
}

async fn project_of<S: Store>(st: &AppState<S>, scope: Scope) -> Option<i64> {
    match scope {
        Scope::Project(p) => Some(p),
        Scope::Task(t) => st.store.task(t).await.ok().flatten().map(|t| t.project_id),
    }
}

/// What a Claude call about to start may do: as usual when nothing holds Claude for extra usage; under the hold, run
/// on its project's armed grant (stopped at what is left) or wait, one call at a time, and otherwise wait for the plan
/// on the hold itself. A project never asked is asked then. Under a hold the provider gave no time for, the check
/// call goes as usual: it is the one call that tells whether the plan has usage again (`crate::resets::probe_due`).
pub async fn admit<S: Store>(st: &AppState<S>, scope: Scope, role: &str) -> Admission {
    let Some(hold) = hold(st) else {
        return Admission::Plan;
    };
    if role == crate::resets::PROBE_ROLE && crate::usage::guessed_hold(&hold) {
        return Admission::Plan;
    }
    let refused = || Admission::Refused(EXTRA_NOT_ALLOWED.to_owned());
    let Some(project) = project_of(st, scope).await else {
        return refused();
    };
    let (grant, state) = match standing_now(st, project, role).await {
        Ok(s) => s,
        Err(why) => {
            crate::steps::note(format!("project {project}: {why}"));
            return refused();
        }
    };
    if state.extra_call_running && matches!(state.grant, Grant::Armed { .. }) {
        return Admission::Busy;
    }
    match super::extra(&held_out(), &state) {
        Ok(Pick::Extra { left_usd }) => match claim(st, project, grant, left_usd) {
            Some(call) => {
                crate::steps::note(format!(
                    "project {project}: a {role} call runs on extra usage, up to {left_usd:.2} USD (grant {grant})"
                ));
                Admission::Extra(ExtraTicket {
                    args: call.budget_args(),
                    hold: Box::new(call),
                })
            }
            None => Admission::Busy,
        },
        Ok(Pick::AskExtra) => {
            if let Err(e) = ask(st, project).await {
                crate::steps::note(format!("project {project}: extra usage not asked: {e}"));
            }
            refused()
        }
        Ok(_) => refused(),
        Err(why) => {
            crate::steps::note(format!(
                "project {project}: a {role} call waits for the plan: {why}"
            ));
            refused()
        }
    }
}

/// The core's [`ClaudeGate`]: every Claude call asks [`admit`].
pub struct Gate<S: Store>(pub AppState<S>);

impl<S: Store> ClaudeGate for Gate<S> {
    fn admit<'a>(
        &'a self,
        scope: Scope,
        role: &'a str,
    ) -> Pin<Box<dyn Future<Output = Admission> + Send + 'a>> {
        Box::pin(admit(&self.0, scope, role))
    }
}
