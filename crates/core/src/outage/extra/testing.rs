//! What the tests of extra usage share: Claude held for it, and a project's grant asked and answered as the API does.

use super::*;
use crate::db::Sqlite;
use crate::outage::ExtraStore;
use crate::usage::ProviderLimit;
use crate::work::{DecisionStore, Run, WorkStore};

/// Every project may buy extra usage up to 5 USD, under a monthly limit of 20 USD.
pub(crate) async fn may_buy(db: &Sqlite) {
    for (key, value) in [(CAP_KEY, 5.0), (crate::money::CAP_KEY, 20.0)] {
        db.set_setting(None, key, Some(&json!(value)))
            .await
            .unwrap();
    }
}

/// Claude began to charge extra usage: it is held for every project that was not allowed it.
pub(crate) fn hold(st: &AppState<Sqlite>) {
    let now = now_ms();
    st.limits.lock().unwrap().insert(
        "claude".into(),
        ProviderLimit {
            provider: "claude".into(),
            until: now + 3_600_000,
            known: true,
            text: EXTRA_NOT_ALLOWED.into(),
            since: now,
        },
    );
}

/// The decision's option with `effect`.
pub(crate) fn option(d: &Decision, effect: &str) -> i64 {
    d.options.iter().find(|o| o.effect == effect).unwrap().id
}

/// `by` answers `decision` with its option of `effect`, as the API does; the decision as it stands then.
pub(crate) async fn answer(
    st: &AppState<Sqlite>,
    decision: i64,
    effect: &str,
    by: &'static str,
) -> Decision {
    let d = st.store.decision(decision).await.unwrap().unwrap();
    let d = st
        .store
        .choose(decision, option(&d, effect), by)
        .await
        .unwrap()
        .unwrap();
    assert!(
        owner_chose(st, &d).await,
        "decision {decision} is about extra usage"
    );
    d
}

pub(crate) async fn grant(st: &AppState<Sqlite>, project: i64) -> ExtraGrant {
    st.store.extra_grant(project).await.unwrap().unwrap()
}

/// Asked (now, unless it was already), both yeses given: the grant is armed. Its two decisions.
pub(crate) async fn armed(st: &AppState<Sqlite>, project: i64) -> (i64, i64) {
    let asked = match ask(st, project).await.unwrap() {
        Some(g) => g,
        None => grant(st, project).await,
    };
    let first = asked.first_decision_id.unwrap();
    answer(st, first, "extra_yes", "owner").await;
    let second = grant(st, project).await.second_decision_id.unwrap();
    answer(st, second, "extra_confirm", "owner").await;
    assert_eq!(grant(st, project).await.state, "armed");
    (first, second)
}

/// A starling's run on Claude that was charged `paid` USD.
pub(crate) async fn spend(st: &AppState<Sqlite>, project: i64, paid: f64) {
    st.record_run(Run {
        project_id: project,
        role: "starling".into(),
        provider: "claude".into(),
        model: "claude-sonnet".into(),
        cost_usd: paid,
        paid_usd: paid,
        ok: true,
        started_at: now_ms(),
        ..Default::default()
    })
    .await
    .unwrap();
}
