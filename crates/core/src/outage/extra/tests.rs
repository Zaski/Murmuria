use super::*;
use crate::db::Sqlite;
use crate::db::tests::store;
use crate::lead::{Lead, LeadError, LeadFuture, LeadInput};
use crate::outage::ExtraStore;
use crate::usage::ProviderLimit;
use crate::work::{DecisionStore, Run, WorkStore};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

/// A lead that is not installed: nothing here may need it.
struct Quiet;
impl Lead for Quiet {
    fn answer(&self, _: LeadInput) -> LeadFuture<'_> {
        Box::pin(async { Err(LeadError::NotInstalled) })
    }
}

/// A project that may buy extra usage up to 5 USD, under a monthly limit of 20 USD.
async fn setup(tag: &str) -> (AppState<Sqlite>, i64) {
    let (db, _) = store(tag).await;
    let project: i64 = sqlx::query_scalar(
        "INSERT INTO projects(name, created_at, updated_at) VALUES ('Faro', 0, 0) RETURNING id",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    db.set_setting(None, WHEN_OUT_KEY, Some(&json!(["extra", "wait"])))
        .await
        .unwrap();
    db.set_setting(None, CAP_KEY, Some(&json!(5.0)))
        .await
        .unwrap();
    db.set_setting(None, crate::money::CAP_KEY, Some(&json!(20.0)))
        .await
        .unwrap();
    (AppState::new(db, Arc::new(Quiet)), project)
}

/// Claude began to charge extra usage: it is held for every project that was not allowed it.
fn hold(st: &AppState<Sqlite>) {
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
fn option(d: &Decision, effect: &str) -> i64 {
    d.options.iter().find(|o| o.effect == effect).unwrap().id
}

/// `by` answers `decision` with its option of `effect`, as the API does; the decision as it stands then.
async fn answer(st: &AppState<Sqlite>, decision: i64, effect: &str, by: &'static str) -> Decision {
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

async fn grant(st: &AppState<Sqlite>, project: i64) -> ExtraGrant {
    st.store.extra_grant(project).await.unwrap().unwrap()
}

/// What a call of `role` could spend on extra usage now, its slot freed at once as if its run were recorded.
async fn left(st: &AppState<Sqlite>, project: i64, role: &str) -> Result<f64, String> {
    let left = may_start(st, project, role).await.map(|call| call.left_usd);
    settled(&st.extra_running, project);
    left
}

/// Asked (now, unless it was already), both yeses given: the grant is armed. Its two decisions.
async fn armed(st: &AppState<Sqlite>, project: i64) -> (i64, i64) {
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

async fn spend(st: &AppState<Sqlite>, project: i64, paid: f64) {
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

#[test]
fn only_the_owners_two_yeses_arm_and_a_no_takes_it_back_both_ways() {
    use Answer::*;
    use Question::*;
    assert_eq!(next("asked", First, Yes, true, true), Move::FirstYes);
    assert_eq!(next("asked", First, Yes, false, true), Move::Stay);
    assert_eq!(next("first_yes", Second, Confirm, true, true), Move::Arm);
    assert_eq!(next("first_yes", Second, Confirm, false, true), Move::Stay);
    // The confirmation alone arms nothing.
    assert_eq!(next("asked", Second, Confirm, true, true), Move::Stay);
    assert_eq!(next("first_yes", Second, Confirm, true, false), Move::Stay);
    // A no, from anyone and on either question, takes back a grant that is open.
    for state in ["asked", "first_yes", "armed"] {
        for question in [First, Second] {
            assert_eq!(next(state, question, No, true, true), Move::Revoke);
            assert_eq!(next(state, question, No, false, true), Move::Revoke);
        }
    }
    assert_eq!(next("revoked", First, No, true, true), Move::Stay);
    // A yes again after a no starts over at the first yes: the confirmation is asked again.
    assert_eq!(next("revoked", First, Yes, true, true), Move::FirstYes);
    assert_eq!(next("revoked", Second, Confirm, true, true), Move::FirstYes);
    assert_eq!(next("revoked", Second, Confirm, true, false), Move::Stay);
    assert_eq!(next("revoked", Second, Confirm, false, true), Move::Stay);
    // An ended grant moves no more.
    for answer in [No, Yes, Confirm] {
        assert_eq!(next("ended", First, answer, true, true), Move::Stay);
        assert_eq!(next("ended", Second, answer, true, true), Move::Stay);
    }
}

#[test]
fn a_call_holds_back_what_the_role_cost_at_least_the_floor() {
    assert_eq!(reservation(None), RESERVATION_FLOOR_USD);
    assert_eq!(reservation(Some(0.1)), RESERVATION_FLOOR_USD);
    assert_eq!(reservation(Some(f64::NAN)), RESERVATION_FLOOR_USD);
    assert_eq!(reservation(Some(1.75)), 1.75);
}

#[test]
fn what_is_left_never_passes_either_cap() {
    let money = |cap, paid| Money {
        month_cap_usd: cap,
        month_paid_usd: paid,
    };
    assert_eq!(left_usd(5.0, 5.0, 1.0, &money(20.0, 0.0)), 4.0);
    // The project's cap lowered after the yes binds at once.
    assert_eq!(left_usd(5.0, 2.0, 1.0, &money(20.0, 0.0)), 1.0);
    // Raised, it does not give more than the owner said yes to.
    assert_eq!(left_usd(5.0, 50.0, 1.0, &money(20.0, 0.0)), 4.0);
    // The month's real money binds too.
    assert_eq!(left_usd(5.0, 5.0, 1.0, &money(20.0, 18.5)), 1.5);
    assert_eq!(left_usd(5.0, 5.0, 6.0, &money(20.0, 0.0)), 0.0);
    assert_eq!(left_usd(5.0, 5.0, 0.0, &money(0.0, 0.0)), 0.0);
}

#[test]
fn a_slot_stays_taken_until_its_run_is_recorded_or_a_while_passes() {
    let running = Running::default();
    assert!(!busy(&running, 1, 1_000));
    running.lock().unwrap().insert(1, None);
    assert!(busy(&running, 1, 1_000));
    assert!(!busy(&running, 2, 1_000));
    // Still running: a recorded run of the project does not free it.
    settled(&running, 1);
    assert!(busy(&running, 1, 1_000));
    running.lock().unwrap().insert(1, Some(1_000));
    assert!(busy(&running, 1, 1_000 + SETTLE_MS - 1));
    assert!(!busy(&running, 1, 1_000 + SETTLE_MS));
    settled(&running, 1);
    assert!(!busy(&running, 1, 1_000));
}

#[tokio::test]
async fn the_owner_is_asked_once_with_the_no_first_and_recommended() {
    let (st, project) = setup("extra-ask").await;
    let g = ask(&st, project).await.unwrap().unwrap();
    assert_eq!((g.state.as_str(), g.cap_usd), ("asked", 5.0));
    let d = st
        .store
        .decision(g.first_decision_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (d.kind.as_str(), d.asked_by.as_str()),
        ("cost", EXTRA_ASKER)
    );
    assert_eq!(d.state, "pending");
    assert!(d.context.contains("5.00 $") && d.context.contains("20.00 $"));
    let effects: Vec<_> = d
        .options
        .iter()
        .map(|o| (o.effect.as_str(), o.recommended))
        .collect();
    assert_eq!(effects, [("extra_no", true), ("extra_yes", false)]);
    assert_eq!(d.options[0].label, "No, seguir con lo siguiente");
    assert_eq!(d.options[1].label, "Sí, comprar uso extra hasta 5.00 $");
    let notices: Vec<_> = st
        .store
        .messages(project)
        .await
        .unwrap()
        .into_iter()
        .filter(|m| m.kind == "notice" && m.body.starts_with("extra_ask|"))
        .collect();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].body, format!("extra_ask|{}|5.00", d.id));
    // One grant at a time: asking again asks nothing.
    assert!(ask(&st, project).await.unwrap().is_none());
    assert_eq!(st.store.decisions(project).await.unwrap().len(), 1);
}

#[tokio::test]
async fn nothing_is_asked_when_the_owner_did_not_choose_paying() {
    let (st, project) = setup("extra-not-chosen").await;
    st.store
        .set_setting(
            None,
            WHEN_OUT_KEY,
            Some(&json!(["provider", "local", "wait"])),
        )
        .await
        .unwrap();
    assert!(ask(&st, project).await.unwrap().is_none());
    st.store
        .set_setting(None, WHEN_OUT_KEY, Some(&json!(["extra", "wait"])))
        .await
        .unwrap();
    st.store
        .set_setting(Some(project), CAP_KEY, Some(&json!(0.0)))
        .await
        .unwrap();
    assert!(ask(&st, project).await.unwrap().is_none());
    assert!(st.store.extra_grant(project).await.unwrap().is_none());
}

#[tokio::test]
async fn extra_usage_starts_only_after_the_owners_two_yeses() {
    let (st, project) = setup("extra-two-yeses").await;
    hold(&st);
    assert!(left(&st, project, "starling").await.is_err());
    let first = ask(&st, project)
        .await
        .unwrap()
        .unwrap()
        .first_decision_id
        .unwrap();
    assert!(left(&st, project, "starling").await.is_err());

    answer(&st, first, "extra_yes", "owner").await;
    let g = grant(&st, project).await;
    assert_eq!(g.state, "first_yes");
    let second = st
        .store
        .decision(g.second_decision_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second.title, "Confírmalo: uso extra hasta 5.00 $ en Faro");
    let effects: Vec<_> = second.options.iter().map(|o| o.effect.as_str()).collect();
    assert_eq!(effects, ["extra_no", "extra_confirm"]);
    let why = may_start(&st, project, "starling").await.unwrap_err();
    assert!(why.contains("both yeses"), "{why}");

    answer(&st, second.id, "extra_confirm", "owner").await;
    assert_eq!(grant(&st, project).await.state, "armed");
    let call = may_start(&st, project, "starling").await.unwrap();
    assert_eq!((call.grant, call.left_usd), (g.id, 5.0));
    assert_eq!(call.budget_args(), crate::claude::max_budget_args(5.0));
}

#[tokio::test]
async fn nobody_but_the_owner_says_yes() {
    let (st, project) = setup("extra-owner-only").await;
    let first = ask(&st, project)
        .await
        .unwrap()
        .unwrap()
        .first_decision_id
        .unwrap();
    let d = st.store.decision(first).await.unwrap().unwrap();
    // The schema refuses Murmuria's yes whatever path writes it.
    let refused = st
        .store
        .choose(first, option(&d, "extra_yes"), "murmuria")
        .await;
    assert!(refused.unwrap_err().to_string().contains("owner_only"));
    assert_eq!(grant(&st, project).await.state, "asked");

    // The API says why.
    let app = crate::api::router(st.clone());
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/decisions/{first}/choose"))
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"option_id": option(&d, "extra_yes"), "by_murmuria": true}).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["code"], "owner_only");
    assert_eq!(grant(&st, project).await.state, "asked");

    // The owner's yes through the API opens the confirmation; Murmuria may not confirm it either.
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/decisions/{first}/choose"))
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"option_id": option(&d, "extra_yes")}).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::OK
    );
    let g = grant(&st, project).await;
    assert_eq!(g.state, "first_yes");
    let second = st
        .store
        .decision(g.second_decision_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    let refused = st
        .store
        .choose(second.id, option(&second, "extra_confirm"), "murmuria")
        .await;
    assert!(refused.unwrap_err().to_string().contains("owner_only"));
    assert_eq!(grant(&st, project).await.state, "first_yes");
    // Murmuria may pick the no for the owner: it costs nothing.
    answer(&st, second.id, "extra_no", "murmuria").await;
    assert_eq!(grant(&st, project).await.state, "revoked");
}

#[tokio::test]
async fn the_schema_refuses_a_grant_armed_without_the_two_yeses() {
    let (st, project) = setup("extra-schema").await;
    let g = ask(&st, project).await.unwrap().unwrap();
    for state in ["first_yes", "armed"] {
        let moved = sqlx::query("UPDATE extra_grants SET state = ? WHERE id = ?")
            .bind(state)
            .bind(g.id)
            .execute(&st.store.pool)
            .await;
        assert!(moved.is_err(), "{state} without the owner");
    }
    let cap = sqlx::query("UPDATE extra_grants SET cap_usd = 500 WHERE id = ?")
        .bind(g.id)
        .execute(&st.store.pool)
        .await;
    assert!(cap.is_err());
}

#[tokio::test]
async fn a_no_on_either_question_revokes_and_a_yes_again_needs_a_new_confirmation() {
    let (st, project) = setup("extra-change").await;
    hold(&st);
    let (first, second) = armed(&st, project).await;

    // No on the confirmation, while armed: revoked at once.
    answer(&st, second, "extra_no", "owner").await;
    assert_eq!(grant(&st, project).await.state, "revoked");
    assert!(left(&st, project, "starling").await.is_err());

    // Confirm again on the same decision: back to the first yes, with a new round to confirm.
    answer(&st, second, "extra_confirm", "owner").await;
    let g = grant(&st, project).await;
    assert_eq!(g.state, "first_yes");
    let round = g.second_decision_id.unwrap();
    assert_ne!(round, second);
    let d = st.store.decision(round).await.unwrap().unwrap();
    assert_eq!(d.previous_id, Some(second));
    assert!(left(&st, project, "starling").await.is_err());
    // The earlier round's yes arms nothing...
    answer(&st, second, "extra_confirm", "owner").await;
    assert_eq!(grant(&st, project).await.state, "first_yes");
    // ...but its no still takes the grant back.
    answer(&st, second, "extra_no", "owner").await;
    assert_eq!(grant(&st, project).await.state, "revoked");

    // Yes on the first question again: a new confirmation, and only it arms.
    answer(&st, first, "extra_yes", "owner").await;
    let g = grant(&st, project).await;
    assert_eq!(g.state, "first_yes");
    let latest = g.second_decision_id.unwrap();
    assert!(latest != second && latest != round);
    answer(&st, latest, "extra_confirm", "owner").await;
    assert_eq!(grant(&st, project).await.state, "armed");
    assert!(left(&st, project, "starling").await.is_ok());

    // No on the first question, while armed: revoked, and a confirmation after it arms nothing.
    answer(&st, first, "extra_no", "owner").await;
    assert_eq!(grant(&st, project).await.state, "revoked");
    answer(&st, latest, "extra_no", "owner").await;
    answer(&st, latest, "extra_confirm", "owner").await;
    assert_eq!(grant(&st, project).await.state, "revoked");
    assert!(left(&st, project, "starling").await.is_err());
}

#[tokio::test]
async fn a_no_before_the_confirmation_revokes_too() {
    let (st, project) = setup("extra-early-no").await;
    let first = ask(&st, project)
        .await
        .unwrap()
        .unwrap()
        .first_decision_id
        .unwrap();
    answer(&st, first, "extra_no", "owner").await;
    let g = grant(&st, project).await;
    assert_eq!((g.state.as_str(), g.second_decision_id), ("revoked", None));
    // The owner changes their mind: the yes opens the confirmation.
    answer(&st, first, "extra_yes", "owner").await;
    assert_eq!(grant(&st, project).await.state, "first_yes");
    let second = grant(&st, project).await.second_decision_id.unwrap();
    // And back: a no on the first question while it waits for the confirmation.
    answer(&st, first, "extra_no", "owner").await;
    assert_eq!(grant(&st, project).await.state, "revoked");
    answer(&st, second, "extra_confirm", "owner").await;
    assert_eq!(grant(&st, project).await.state, "revoked");
}

#[tokio::test]
async fn extra_usage_never_passes_the_projects_cap() {
    let (st, project) = setup("extra-project-cap").await;
    hold(&st);
    armed(&st, project).await;
    let g = grant(&st, project).await;
    for _ in 0..3 {
        spend(&st, project, 1.0).await;
    }
    // The paid runs count against the grant they ran on.
    assert_eq!(st.store.extra_spent(g.id).await.unwrap(), 3.0);
    assert_eq!(left(&st, project, "starling").await.unwrap(), 2.0);
    spend(&st, project, 1.75).await;
    // 0.25 left does not cover one call.
    let why = may_start(&st, project, "starling").await.unwrap_err();
    assert!(why.contains("spent"), "{why}");
    // Nor does what is left when the role's last call cost more than that.
    let (st, project) = setup("extra-project-cap-costly").await;
    hold(&st);
    armed(&st, project).await;
    spend(&st, project, 3.0).await;
    assert!(left(&st, project, "starling").await.is_err());
}

#[tokio::test]
async fn a_cap_lowered_after_the_yes_binds_at_once() {
    let (st, project) = setup("extra-cap-lowered").await;
    hold(&st);
    armed(&st, project).await;
    st.store
        .set_setting(Some(project), CAP_KEY, Some(&json!(1.0)))
        .await
        .unwrap();
    assert_eq!(left(&st, project, "starling").await.unwrap(), 1.0);
    st.store
        .set_setting(Some(project), CAP_KEY, Some(&json!(0.25)))
        .await
        .unwrap();
    assert!(left(&st, project, "starling").await.is_err());
    // Taking `extra` out of the ways to go on stops it as well.
    st.store
        .set_setting(Some(project), CAP_KEY, None)
        .await
        .unwrap();
    assert!(left(&st, project, "starling").await.is_ok());
    st.store
        .set_setting(Some(project), WHEN_OUT_KEY, Some(&json!(["wait"])))
        .await
        .unwrap();
    assert!(left(&st, project, "starling").await.is_err());
}

#[tokio::test]
async fn extra_usage_never_passes_the_months_real_money() {
    let (st, project) = setup("extra-money-cap").await;
    hold(&st);
    armed(&st, project).await;
    st.store
        .set_setting(None, crate::money::CAP_KEY, Some(&json!(2.0)))
        .await
        .unwrap();
    assert_eq!(left(&st, project, "starling").await.unwrap(), 2.0);
    spend(&st, project, 2.0).await;
    assert!(left(&st, project, "starling").await.is_err());
    st.store
        .set_setting(None, crate::money::CAP_KEY, Some(&json!(0.0)))
        .await
        .unwrap();
    assert!(left(&st, project, "starling").await.is_err());
}

#[tokio::test]
async fn the_reservation_follows_what_the_role_cost() {
    let (st, project) = setup("extra-reservation").await;
    hold(&st);
    armed(&st, project).await;
    // A plan run that would have cost 4.75 paid by use: one more call may not fit in what is left.
    st.record_run(Run {
        project_id: project,
        role: "integrator".into(),
        provider: "claude".into(),
        cost_usd: 4.75,
        ok: true,
        started_at: now_ms(),
        ..Default::default()
    })
    .await
    .unwrap();
    assert_eq!(
        st.store
            .costliest_recent_run(project, "integrator", RESERVATION_RUNS)
            .await
            .unwrap(),
        Some(4.75)
    );
    spend(&st, project, 0.5).await;
    assert!(left(&st, project, "integrator").await.is_err());
    assert!(left(&st, project, "starling").await.is_ok());
}

#[tokio::test]
async fn one_extra_call_of_a_project_at_a_time() {
    let (st, project) = setup("extra-one-at-a-time").await;
    hold(&st);
    armed(&st, project).await;
    let call = may_start(&st, project, "starling").await.unwrap();
    let why = may_start(&st, project, "starling").await.unwrap_err();
    assert!(why.contains("running"), "{why}");
    // It ended, but what it spent is not counted yet.
    drop(call);
    assert!(may_start(&st, project, "starling").await.is_err());
    spend(&st, project, 0.5).await;
    assert_eq!(left(&st, project, "starling").await.unwrap(), 4.5);
}

#[tokio::test]
async fn the_gate_lets_claude_go_on_only_on_an_armed_grant() {
    let (st, project) = setup("extra-gate").await;
    let scope = Scope::Project(project);
    // Without the hold, the plan as usual.
    assert!(matches!(
        admit(&st, scope, "starling").await,
        Admission::Plan
    ));
    hold(&st);
    // Never asked: refused, and the owner is asked.
    match admit(&st, scope, "starling").await {
        Admission::Refused(text) => assert_eq!(text, EXTRA_NOT_ALLOWED),
        _ => panic!("refused"),
    }
    let first = grant(&st, project).await.first_decision_id.unwrap();
    assert!(matches!(
        admit(&st, scope, "starling").await,
        Admission::Refused(_)
    ));
    answer(&st, first, "extra_yes", "owner").await;
    assert!(matches!(
        admit(&st, scope, "starling").await,
        Admission::Refused(_)
    ));
    let second = grant(&st, project).await.second_decision_id.unwrap();
    answer(&st, second, "extra_confirm", "owner").await;
    let ticket = match admit(&st, scope, "starling").await {
        Admission::Extra(t) => t,
        _ => panic!("extra"),
    };
    assert_eq!(ticket.args, crate::claude::max_budget_args(5.0));
    assert!(ticket.args.iter().any(|a| a == "--max-budget-usd"));
    // While it runs, the next call of the project waits.
    assert!(matches!(
        admit(&st, scope, "starling").await,
        Admission::Busy
    ));
    drop(ticket);
    spend(&st, project, 1.0).await;
    assert!(matches!(
        admit(&st, scope, "starling").await,
        Admission::Extra(_)
    ));
    // Asked once only.
    let asked = st.store.decisions(project).await.unwrap();
    assert_eq!(
        asked
            .iter()
            .filter(|d| d.title.starts_with("¿Comprar"))
            .count(),
        1
    );
}

#[tokio::test]
async fn the_scheduler_goes_on_under_the_hold_only_for_an_armed_project() {
    let (st, project) = setup("extra-scheduler").await;
    hold(&st);
    assert!(!may_go_on(&st, project).await);
    // It asked the owner.
    assert_eq!(grant(&st, project).await.state, "asked");
    assert!(!may_go_on(&st, project).await);
    armed(&st, project).await;
    assert!(may_go_on(&st, project).await);
}

#[tokio::test]
async fn arming_releases_the_work_the_plan_held() {
    let (st, project) = setup("extra-release").await;
    let held_task: i64 = sqlx::query_scalar(
        "INSERT INTO tasks(project_id, parent_id, title, department, created_at, updated_at, state_changed_at)
         VALUES (?, NULL, 'Held', 'engineering', 0, 0, 0) RETURNING id",
    )
    .bind(project)
    .fetch_one(&st.store.pool)
    .await
    .unwrap();
    let until = now_ms() + 3_600_000;
    sqlx::query("UPDATE tasks SET paused_until = ?, pause_reason = ? WHERE id = ?")
        .bind(until)
        .bind(format!("limit|{until}|claude"))
        .bind(held_task)
        .execute(&st.store.pool)
        .await
        .unwrap();
    armed(&st, project).await;
    let (paused_until, reason): (Option<i64>, String) =
        sqlx::query_as("SELECT paused_until, pause_reason FROM tasks WHERE id = ?")
            .bind(held_task)
            .fetch_one(&st.store.pool)
            .await
            .unwrap();
    assert!(paused_until.is_some_and(|t| t < until));
    assert_eq!(reason, "");
}

#[tokio::test]
async fn the_grant_ends_with_the_window_and_the_next_outage_asks_again() {
    let (st, project) = setup("extra-window").await;
    hold(&st);
    armed(&st, project).await;
    let g = grant(&st, project).await;
    // A call that read the plan under 100 % with no extra usage: the plan started again.
    let signal = crate::claude::RateSignal {
        window: "five_hour".into(),
        status: "allowed".into(),
        resets_at: None,
        utilization: Some(12.0),
        overage: false,
    };
    st.saw_plan(project, "claude", &[signal], now_ms(), true)
        .await;
    assert!(!held(&st));
    assert!(st.store.extra_grant(project).await.unwrap().is_none());
    let state: String = sqlx::query_scalar("SELECT state FROM extra_grants WHERE id = ?")
        .bind(g.id)
        .fetch_one(&st.store.pool)
        .await
        .unwrap();
    assert_eq!(state, "ended");
    // The answers of the ended grant move nothing.
    answer(&st, g.second_decision_id.unwrap(), "extra_no", "owner").await;
    answer(&st, g.second_decision_id.unwrap(), "extra_confirm", "owner").await;
    let state: String = sqlx::query_scalar("SELECT state FROM extra_grants WHERE id = ?")
        .bind(g.id)
        .fetch_one(&st.store.pool)
        .await
        .unwrap();
    assert_eq!(state, "ended");
    // The next outage: nothing goes on without two new yeses.
    hold(&st);
    assert!(left(&st, project, "starling").await.is_err());
    let again = ask(&st, project).await.unwrap().unwrap();
    assert_ne!(again.id, g.id);
    assert_eq!(again.state, "asked");
    // A limit that lifts ends it as well.
    end_window(&st, now_ms()).await;
    assert!(st.store.extra_grant(project).await.unwrap().is_none());
}

#[tokio::test]
async fn a_plan_run_is_no_spend_of_the_grant() {
    let (st, project) = setup("extra-plan-run").await;
    armed(&st, project).await;
    let g = grant(&st, project).await;
    st.record_run(Run {
        project_id: project,
        role: "starling".into(),
        provider: "claude".into(),
        cost_usd: 2.0,
        ok: true,
        started_at: now_ms(),
        ..Default::default()
    })
    .await
    .unwrap();
    assert_eq!(st.store.extra_spent(g.id).await.unwrap(), 0.0);
    spend(&st, project, 0.75).await;
    let ids: Vec<Option<i64>> = sqlx::query_scalar("SELECT extra_grant_id FROM runs ORDER BY id")
        .fetch_all(&st.store.pool)
        .await
        .unwrap();
    assert_eq!(ids, [None, Some(g.id)]);
    assert_eq!(st.store.extra_spent(g.id).await.unwrap(), 0.75);
}

#[tokio::test]
async fn a_decision_about_something_else_is_not_extra_usage() {
    let (st, project) = setup("extra-other").await;
    let d = st
        .store
        .add_decision(
            project,
            NewDecision {
                title: "Colour".into(),
                options: vec![
                    NewOption {
                        label: "Blue".into(),
                        ..Default::default()
                    },
                    NewOption {
                        label: "Red".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let d = st
        .store
        .choose(d.id, d.options[0].id, "murmuria")
        .await
        .unwrap()
        .unwrap();
    assert!(!owner_chose(&st, &d).await);
}
