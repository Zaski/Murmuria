//! Project direction end to end, with a scripted director: the hand-off, the stored classification, the council's
//! limit, kickoff, the budget, revocation, the gates, the fallback and the release of heads.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::db::tests::store;
use crate::db::{NewProject, ProjectStore, Sqlite};
use crate::departments::DepartmentStore;
use crate::envelope::open;
use crate::lead::{Lead, LeadError, LeadFuture, LeadInput, LeadOutput};
use crate::pipeline::PipelineStore;
use crate::requests::{NewPoint, NewRequest, RequestStore};
use crate::work::{DecisionStore, LeadTurn, WorkStore};

const WORDS: &str = "Quiero una web para mi panadería, con tienda, y que mi madre la pueda llevar.";

fn new_request() -> NewRequest {
    let point = |text: &str, quote: &str, d: &str| NewPoint {
        kind: "must".into(),
        text: text.into(),
        owner_text: text.into(),
        quotes: vec![quote.into()],
        departments: vec![d.into()],
    };
    NewRequest {
        title: "bakery site with a shop".into(),
        owner_title: "Web de la panadería".into(),
        language: "es".into(),
        points: vec![
            point(
                "a site for the bakery",
                "una web para mi panadería",
                "engineering",
            ),
            point("an online shop", "con tienda", "engineering"),
            point(
                "easy to run for a non-technical user",
                "mi madre la pueda llevar",
                "uiux",
            ),
        ],
        open: vec![NewPoint {
            kind: "open".into(),
            text: "payment provider".into(),
            owner_text: "con qué se cobra".into(),
            ..Default::default()
        }],
        refers_to: String::new(),
    }
}

type Script = dyn Fn(&DirectorCall, usize) -> Result<Value, CallError> + Send + Sync;

/// A director that answers from a script and keeps every call it got.
struct Fake {
    script: Box<Script>,
    calls: Mutex<Vec<DirectorCall>>,
    delay: Duration,
}

impl Fake {
    fn new(
        script: impl Fn(&DirectorCall, usize) -> Result<Value, CallError> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            script: Box::new(script),
            calls: Mutex::default(),
            delay: Duration::ZERO,
        })
    }

    fn calls(&self) -> Vec<DirectorCall> {
        self.calls.lock().unwrap().clone()
    }

    fn count(&self, role: &str) -> usize {
        self.calls()
            .iter()
            .filter(|c| c.seat.role() == role)
            .count()
    }
}

impl Director for Fake {
    fn call(&self, call: DirectorCall) -> DirectorFuture<'_> {
        Box::pin(async move {
            let n = {
                let mut calls = self.calls.lock().unwrap();
                calls.push(call.clone());
                calls.len()
            };
            if !self.delay.is_zero() {
                tokio::time::sleep(self.delay).await;
            }
            let structured = (self.script)(&call, n)?;
            Ok(DirectorReply {
                structured,
                model: call.model.clone(),
                effort: call.effort.clone(),
                tokens_in: 10,
                tokens_out: 5,
                cost_usd: 0.25,
                duration_ms: 100,
                ..Default::default()
            })
        })
    }
}

/// Trina, counted: she must not be called for Project direction's decisions.
struct Trina(AtomicUsize);

impl Lead for Trina {
    fn answer(&self, input: LeadInput) -> LeadFuture<'_> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            if input.owner_words.contains("panadería") {
                Ok(LeadOutput {
                    reply: "Apuntado.".into(),
                    request: Some(new_request()),
                    model: "test".into(),
                    ..Default::default()
                })
            } else {
                Err(LeadError::NotInstalled)
            }
        })
    }
}

/// Rumbo's answer for the bakery request.
fn answer(size: &str, coordination: &str) -> Value {
    json!({
        "size": size, "types": ["web"], "criticality": "normal", "template": "web",
        "coordination": coordination,
        "summary": "A bakery site with a shop: UI/UX shapes it for a non-technical user, Engineering builds it.",
        "owner_summary": "Una web con tienda para la panadería, fácil de llevar.",
        "needs_owner": false,
        "team": [
            {"department": "uiux", "why": "A non-technical user must run it", "owner_why": "Tu madre la tiene que llevar",
             "points": ["R1.3"], "assignment": "Design screens a non-technical person can run",
             "context": "The owner's mother runs the shop day to day"},
            {"department": "engineering", "why": "Build the site and the shop", "owner_why": "Construye la web y la tienda",
             "points": ["R1.1", "R1.2"], "assignment": "Build the site and the shop",
             "context": "A small bakery; the payment provider is settled in Decisions"}
        ],
        "left_out": [{"department": "art", "why": "No new artwork asked", "owner_why": "No pediste ilustraciones"}],
        "tasks": [
            {"department": "uiux", "title": "Pantallas sencillas", "objective": "Design the screens of the site",
             "done_when": "The screens are drawn", "size": "normal", "after": []},
            {"department": "engineering", "title": "Web y tienda", "objective": "Build the site and the shop",
             "done_when": "The site runs with a shop", "size": "normal", "after": [1]}
        ],
        "decisions": [{
            "title": "Con qué se cobra", "summary": "Cómo pagan los clientes",
            "context": "Stripe es lo habitual; cambiarlo después obliga a rehacer el pago.",
            "kind": "technical", "recommendation": "Stripe es lo más sencillo", "about": "open:1",
            "basis": "alone", "owner_level": false,
            "options": [
                {"label": "Stripe", "summary": "Pago con tarjeta", "details": "", "pros": "sencillo",
                 "cons": "comisión", "recommended": true},
                {"label": "Bizum", "summary": "Pago con el móvil", "details": "", "pros": "conocido",
                 "cons": "manual", "recommended": false}
            ]
        }],
        "consult": [], "rulings": []
    })
}

struct Setup {
    db: Sqlite,
    st: AppState<Sqlite>,
    /// The same state without a director, as the API runs it in these tests: jobs wait for `run_pending`.
    api: AppState<Sqlite>,
    trina: Arc<Trina>,
    project: i64,
    _dir: PathBuf,
}

async fn setup(tag: &str, fake: Arc<Fake>) -> Setup {
    let (db, dir) = store(tag).await;
    let project = db
        .create_project(NewProject {
            name: "Panadería".into(),
            description: String::new(),
            folder: None,
        })
        .await
        .unwrap()
        .id;
    db.set_autorun(Some(project), true).await.unwrap();
    let trina = Arc::new(Trina(AtomicUsize::new(0)));
    let api = AppState::new(db.clone(), trina.clone());
    let st = api.clone().with_director(fake);
    Setup {
        db,
        st,
        api,
        trina,
        project,
        _dir: dir,
    }
}

/// Trina's turn that hands the bakery request over; returns its number.
async fn hand_over(s: &Setup) -> i64 {
    s.db.add_message(s.project, "user", "text", WORDS)
        .await
        .unwrap();
    let keys: Vec<String> = ["engineering", "uiux", "art"].map(String::from).into();
    let request = crate::requests::fit(&new_request(), WORDS, &keys);
    let (_, number) =
        s.db.record_lead_turn(LeadTurn {
            project_id: s.project,
            reply: "Apuntado.".into(),
            owner_words: WORDS.into(),
            request,
            ..Default::default()
        })
        .await
        .unwrap();
    number.expect("a request was stored")
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn notices(s: &Setup) -> Vec<String> {
    s.db.messages(s.project)
        .await
        .unwrap()
        .into_iter()
        .filter(|m| m.kind == "notice")
        .map(|m| m.body)
        .collect()
}

async fn plan_states(db: &Sqlite, request_id: i64) -> Vec<(i64, String)> {
    sqlx::query_as(
        "SELECT version, state FROM direction_plans WHERE request_id = ? ORDER BY version",
    )
    .bind(request_id)
    .fetch_all(&db.pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_handed_over_request_is_classified_convened_and_filed() {
    let fake = Fake::new(|_, _| Ok(answer("improvement", "relay")));
    let s = setup("dir-filed", fake.clone()).await;
    let n = hand_over(&s).await;
    assert!(
        s.db.next_job(s.project).await.unwrap().is_some(),
        "the request waits with its job"
    );
    assert_eq!(run_pending(&s.st, s.project).await, Gate::Idle);
    assert_eq!(fake.count("direction"), 1);

    // What Rumbo read: the hand-off as data.
    let first = &fake.calls()[0];
    let o = open(first.message.text()).unwrap();
    assert_eq!(o.block("owner_words"), Some(WORDS));
    assert!(o.block("request_brief").is_some_and(|b| b.contains("R1.3")));
    assert_eq!(o.all("open_item"), ["open:1 payment provider"]);
    assert!(o.all("department").iter().any(|d| d.starts_with("uiux:")));
    assert!(
        !o.all("department")
            .iter()
            .any(|d| d.starts_with("service:"))
    );
    assert_eq!(
        (first.model.as_str(), first.effort.as_str()),
        ("opus", "high")
    );
    assert!(first.key < -1_000_000_000);

    // The classification, team and context per head are stored.
    let v = s.db.plan_view(s.project, n).await.unwrap().expect("a plan");
    assert_eq!((v.version, v.state.as_str()), (1, "filed"));
    assert_eq!(
        (
            v.size.as_str(),
            v.template.as_str(),
            v.coordination.as_str()
        ),
        ("improvement", "web", "relay")
    );
    assert_eq!(v.types, ["web"]);
    let convened: Vec<&str> = v
        .team
        .iter()
        .filter(|m| m.state == "convened")
        .map(|m| m.department.as_str())
        .collect();
    assert_eq!(convened, ["uiux", "engineering"], "in relay order");
    let eng = v
        .team
        .iter()
        .find(|m| m.department == "engineering")
        .unwrap();
    assert_eq!(eng.points, ["R1.1", "R1.2"]);
    assert_eq!(eng.assignment, "Build the site and the shop");
    assert!(eng.context.contains("small bakery"));
    assert!(
        v.team
            .iter()
            .any(|m| m.department == "art" && m.state == "left_out")
    );
    assert_eq!(v.estimate.basis, "defaults");
    // Two normal tasks by default, on top of what planning spent.
    assert!((v.estimate.usd - 6.25).abs() < 1e-9);
    assert!((v.estimate.spent_usd - 0.25).abs() < 1e-9);
    assert!(v.estimate.fits);

    // The tasks reach the pipeline, with what each head was told.
    let tasks = s.db.tasks(s.project).await.unwrap();
    assert_eq!(tasks.len(), 2);
    assert!(
        tasks
            .iter()
            .all(|t| t.request_id == Some(v.request_id) && t.state == "todo")
    );
    let build = tasks
        .iter()
        .find(|t| t.department == "engineering")
        .unwrap();
    assert!(
        build
            .objective
            .contains("From Project direction (R-1, engineering):")
    );
    assert!(
        build
            .objective
            .contains("Assignment: Build the site and the shop")
    );
    assert!(build.objective.contains("- R1.2 an online shop"));
    assert!(v.tasks.iter().all(|t| t.task_id.is_some()));

    // The choice taken on the owner's behalf, with its consequences, in Decisions.
    let decisions = s.db.decisions(s.project).await.unwrap();
    let d = decisions
        .iter()
        .find(|d| d.purpose == "behalf")
        .expect("a behalf decision");
    assert_eq!(
        (d.state.as_str(), d.decided_by.as_deref()),
        ("decided", Some("murmuria"))
    );
    assert_eq!(
        (d.asked_by.as_str(), d.basis.as_str()),
        ("direction", "alone")
    );
    assert_eq!(d.request_id, Some(v.request_id));
    assert!(d.context.contains("rehacer"));
    assert_eq!(d.group_title.as_deref(), Some("R-1 Web de la panadería"));
    assert_eq!(v.decisions.len(), 1);
    assert_eq!(v.decisions[0].chosen_label, "Stripe");

    // The departments follow the plan for this request.
    let deps = s.db.departments(s.project, Some(n)).await.unwrap();
    let eng = deps.iter().find(|d| d.key == "engineering").unwrap();
    assert!(eng.active && eng.source == Source::Rumbo);

    // Every call is a run of the request.
    let runs: Vec<(String, Option<i64>)> =
        sqlx::query_as("SELECT role, request_id FROM runs WHERE project_id = ? ORDER BY id")
            .bind(s.project)
            .fetch_all(&s.db.pool)
            .await
            .unwrap();
    assert_eq!(runs, [("direction".to_owned(), Some(v.request_id))]);
    assert!(
        s.db.next_job(s.project).await.unwrap().is_none(),
        "the job is done"
    );

    // The panel's list and the plan page.
    let app = crate::api::router(s.api.clone());
    let (status, list) = call(
        &app,
        "GET",
        &format!("/api/projects/{}/requests", s.project),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let brief = &list[0]["direction"];
    let mut keys: Vec<&str> = brief
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "coordination",
            "departments",
            "fits",
            "kickoff_decision",
            "owner_summary",
            "size",
            "state",
            "task_count",
            "tasks_done",
            "template",
            "types",
            "version",
            "week_pct"
        ]
    );
    assert_eq!(brief["departments"], json!(["uiux", "engineering"]));
    assert_eq!(list[0]["state"], json!("filed"));
    let (status, page) = call(
        &app,
        "GET",
        &format!("/api/projects/{}/requests/{n}/plan", s.project),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["state"], json!("filed"));
    assert_eq!(
        page["plan"]["team"][1]["assignment"],
        json!("Build the site and the shop")
    );
    assert_eq!(page["plan"]["estimate"]["basis"], json!("defaults"));
    assert_eq!(page["plan"]["tasks"][1]["after"], json!([1]));
    let (status, _) = call(
        &app,
        "GET",
        &format!("/api/projects/{}/requests/9/plan", s.project),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Trina reads where each request stands.
    let lines = s.db.plan_lines(s.project, 8).await.unwrap();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with("- request R-1 [filed] Project direction: A bakery site"));
}

#[tokio::test]
async fn trinas_hand_off_starts_project_direction_on_its_own() {
    let fake = Fake::new(|_, _| Ok(answer("improvement", "relay")));
    let s = setup("dir-handoff", fake.clone()).await;
    let app = crate::api::router(s.st.clone());
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/projects/{}/messages", s.project),
        Some(json!({"text": WORDS})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let mut plan = None;
    for _ in 0..200 {
        plan = s.db.plan_view(s.project, 1).await.unwrap();
        if plan.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let plan = plan.expect("Rumbo planned the request Trina handed over");
    assert_eq!(plan.state, "filed");
    assert_eq!(s.trina.0.load(Ordering::SeqCst), 1);
    assert_eq!(s.db.tasks(s.project).await.unwrap().len(), 2);
}

#[tokio::test]
async fn the_council_stops_at_two_rounds() {
    // Every head always objects with evidence, and Rumbo accepts every objection.
    let fake = Fake::new(|c, _| match &c.seat {
        Seat::Head(d) => Ok(json!({"agree": false, "objections": [
            {"about": format!("{d} needs more time"), "evidence": "R1.3 asks for a non-technical user",
             "change": "split the task"}
        ]})),
        _ => {
            let mut a = answer("improvement", "council");
            a["rulings"] = json!([
                {"objection": "C1", "ruling": "accepted", "reason": "fair"},
                {"objection": "C2", "ruling": "partly", "reason": "in part"}
            ]);
            Ok(a)
        }
    });
    let s = setup("dir-council", fake.clone()).await;
    let n = hand_over(&s).await;
    assert_eq!(run_pending(&s.st, s.project).await, Gate::Idle);
    // One plan and one ruling per round; two rounds, never a third.
    assert_eq!(fake.count("direction"), 1 + MAX_COUNCIL_ROUNDS as usize);
    assert_eq!(fake.count("head"), 2 * MAX_COUNCIL_ROUNDS as usize);
    let v = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    assert_eq!(v.council_rounds, 2);
    assert_eq!(v.council.len(), 4);
    assert!(v.council.iter().all(|c| c.round <= 2 && !c.agreed));
    assert_eq!(
        v.council
            .iter()
            .map(|c| c.ruling.as_str())
            .collect::<Vec<_>>(),
        ["accepted", "partly", "accepted", "partly"]
    );
    // What the rulings read: each objection as data, with its code.
    let ruling = fake
        .calls()
        .into_iter()
        .filter(|c| c.seat == Seat::Rumbo)
        .nth(1)
        .unwrap();
    let o = open(ruling.message.text()).unwrap();
    assert_eq!(o.all("council_objection").len(), 2);
    assert!(o.all("council_objection")[0].starts_with("C1 from uiux:"));
    assert!(o.block("current_plan").is_some());
    // The database refuses a third round as well.
    let third = sqlx::query(
        "INSERT INTO direction_council(plan_id, round, department, agreed, objection, evidence, change, ruling, reason)
         VALUES (?, 3, 'uiux', 0, 'x', 'y', 'z', '', '')",
    )
    .bind(v.id)
    .execute(&s.db.pool)
    .await;
    assert!(third.is_err());
    let unproven = sqlx::query(
        "INSERT INTO direction_council(plan_id, round, department, agreed, objection, evidence, change, ruling, reason)
         VALUES (?, 1, 'uiux', 0, 'x', '  ', 'z', '', '')",
    )
    .bind(v.id)
    .execute(&s.db.pool)
    .await;
    assert!(
        unproven.is_err(),
        "an objection without evidence is never stored"
    );
}

#[tokio::test]
async fn objections_without_evidence_end_the_council_in_one_round() {
    let fake = Fake::new(|c, _| match &c.seat {
        Seat::Head(_) => Ok(json!({"agree": false, "objections": [
            {"about": "I do not like it", "evidence": " ", "change": "redo it"}
        ]})),
        _ => Ok(answer("improvement", "council")),
    });
    let s = setup("dir-council-none", fake.clone()).await;
    let n = hand_over(&s).await;
    run_pending(&s.st, s.project).await;
    assert_eq!(fake.count("direction"), 1, "nothing to rule on");
    assert_eq!(fake.count("head"), 2);
    let v = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    assert_eq!(v.council_rounds, 1);
    assert!(v.council.iter().all(|c| c.agreed && c.ruling.is_empty()));
    assert_eq!(v.state, "filed");
}

#[tokio::test]
async fn revoking_a_choice_plans_the_request_again() {
    let fake = Fake::new(|_, _| Ok(answer("improvement", "relay")));
    let s = setup("dir-revoke", fake.clone()).await;
    let n = hand_over(&s).await;
    run_pending(&s.st, s.project).await;
    let v1 = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    let tasks = s.db.tasks(s.project).await.unwrap();
    let design = tasks.iter().find(|t| t.department == "uiux").unwrap().id;
    let build = tasks
        .iter()
        .find(|t| t.department == "engineering")
        .unwrap()
        .id;
    s.db.set_task_state(design, "done").await.unwrap();
    // Its head wrote an order and a summary: Rumbo reads what the head made of the piece, never its orders.
    sqlx::query(
        "INSERT INTO head_plans(piece_id, batch, department, summary, settled, created_at)
         VALUES (?, 1, 'uiux', 'SECRET-HEAD-SUMMARY', '', 0)",
    )
    .bind(design)
    .execute(&s.db.pool)
    .await
    .unwrap();
    let order: i64 = sqlx::query_scalar(
        "INSERT INTO tasks(project_id, parent_id, title, objective, department, created_by, stage, state,
                           created_at, updated_at, state_changed_at)
         VALUES (?, ?, 'Order', 'SECRET-ORDER-WHAT', 'uiux', 'head', 'done', 'done', 0, 0, 0) RETURNING id",
    )
    .bind(s.project)
    .bind(design)
    .fetch_one(&s.db.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO work_orders(task_id, piece_id, batch, position, specialty, starlings, formation, rounds, model,
                                 effort, location, why, created_at)
         VALUES (?, ?, 1, 1, 'flows', 1, 'solo', 3, 'sonnet', 'auto', 'remote', 'SECRET-ORDER-WHY', 0)",
    )
    .bind(order)
    .bind(design)
    .execute(&s.db.pool)
    .await
    .unwrap();
    let d =
        s.db.decisions(s.project)
            .await
            .unwrap()
            .into_iter()
            .find(|d| d.purpose == "behalf")
            .unwrap();
    let stripe = d.options.iter().find(|o| o.label == "Stripe").unwrap().id;
    let bizum = d.options.iter().find(|o| o.label == "Bizum").unwrap().id;
    let app = crate::api::router(s.api.clone());
    let users = |m: &[crate::work::Message]| m.iter().filter(|m| m.author == "user").count();
    let before = users(&s.db.messages(s.project).await.unwrap());

    // Choosing Rumbo's own option changes nothing.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/decisions/{}/choose", d.id),
        Some(json!({"option_id": stripe})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(s.db.next_job(s.project).await.unwrap().is_none());

    // Another option revokes it: the request is planned again, and Trina hears nothing.
    let (status, back) = call(
        &app,
        "POST",
        &format!("/api/decisions/{}/choose", d.id),
        Some(json!({"option_id": bizum})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(back["decided_by"], json!("owner"));
    let job =
        s.db.next_job(s.project)
            .await
            .unwrap()
            .expect("a replan job");
    assert_eq!((job.kind.as_str(), job.decision_id), ("replan", Some(d.id)));
    assert_eq!(users(&s.db.messages(s.project).await.unwrap()), before);
    assert_eq!(s.trina.0.load(Ordering::SeqCst), 0);
    assert_eq!(
        s.db.request(s.project, n)
            .await
            .unwrap()
            .unwrap()
            .summary
            .state,
        "replanning"
    );

    run_pending(&s.st, s.project).await;
    let replan = fake.calls().last().unwrap().clone();
    let o = open(replan.message.text()).unwrap();
    assert!(
        o.block("owner_note")
            .is_some_and(|t| t.contains("«Bizum» instead of «Stripe»"))
    );
    assert_eq!(o.all("owner_decision"), ["Con qué se cobra: Bizum"]);
    assert_eq!(
        o.all("done_work"),
        ["Pantallas sencillas [done] (uiux): SECRET-HEAD-SUMMARY"]
    );
    assert!(
        !replan.message.text().contains("SECRET-ORDER"),
        "Rumbo never reads the work orders"
    );
    assert!(o.block("current_plan").is_some());

    assert_eq!(
        plan_states(&s.db, v1.request_id).await,
        [(1, "superseded".to_owned()), (2, "filed".to_owned())]
    );
    let tasks = s.db.tasks(s.project).await.unwrap();
    let state = |id: i64| tasks.iter().find(|t| t.id == id).unwrap().state.clone();
    assert_eq!(state(design), "done", "done work stays");
    assert_eq!(state(build), "cancelled", "work not started is replaced");
    // The owner's choice is never recorded again as Rumbo's.
    let behalf =
        s.db.decisions(s.project)
            .await
            .unwrap()
            .into_iter()
            .filter(|d| d.purpose == "behalf")
            .count();
    assert_eq!(behalf, 1);
    assert!(
        notices(&s)
            .await
            .iter()
            .any(|b| b == "replanned|1|2|Web de la panadería")
    );
}

#[tokio::test]
async fn a_big_request_waits_for_the_go_ahead() {
    let fake = Fake::new(|_, _| Ok(answer("project", "relay")));
    let s = setup("dir-kickoff", fake.clone()).await;
    let n = hand_over(&s).await;
    run_pending(&s.st, s.project).await;
    let v = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    assert_eq!((v.state.as_str(), v.kickoff), ("kickoff", true));
    assert!(
        s.db.tasks(s.project).await.unwrap().is_empty(),
        "nothing is spent before the go-ahead"
    );
    let kickoff =
        s.db.decision(v.decision_id.unwrap())
            .await
            .unwrap()
            .unwrap();
    assert_eq!(kickoff.purpose, "kickoff");
    let effects: Vec<(&str, &str, bool)> = kickoff
        .options
        .iter()
        .map(|o| (o.label.as_str(), o.effect.as_str(), o.recommended))
        .collect();
    assert_eq!(
        effects,
        [("Adelante", "go", true), ("No seguir", "dropped", false)]
    );
    assert!(
        notices(&s)
            .await
            .contains(&format!("kickoff|1|{}|Web de la panadería", kickoff.id))
    );

    // Asking for another plan: a new round, still at its kickoff.
    let app = crate::api::router(s.api.clone());
    s.db.set_comment(kickoff.id, "Sin tienda por ahora")
        .await
        .unwrap();
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/decisions/{}/feedback", kickoff.id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s.trina.0.load(Ordering::SeqCst), 0);
    run_pending(&s.st, s.project).await;
    let o = open(fake.calls().last().unwrap().message.text()).unwrap();
    assert!(
        o.block("owner_note")
            .is_some_and(|t| t.contains("Sin tienda por ahora"))
    );
    let v2 = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    assert_eq!((v2.version, v2.state.as_str()), (2, "kickoff"));
    let second =
        s.db.decision(v2.decision_id.unwrap())
            .await
            .unwrap()
            .unwrap();
    assert_eq!(second.previous_id, Some(kickoff.id));

    // Go ahead: the tasks are filed.
    let go = second.options.iter().find(|o| o.effect == "go").unwrap().id;
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/decisions/{}/choose", second.id),
        Some(json!({"option_id": go})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        s.db.plan_view(s.project, n).await.unwrap().unwrap().state,
        "filed"
    );
    assert_eq!(s.db.tasks(s.project).await.unwrap().len(), 2);
    assert_eq!(s.trina.0.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn not_going_on_drops_the_plan_without_spending() {
    let fake = Fake::new(|_, _| Ok(answer("project", "relay")));
    let s = setup("dir-drop", fake).await;
    let n = hand_over(&s).await;
    run_pending(&s.st, s.project).await;
    let v = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    let kickoff =
        s.db.decision(v.decision_id.unwrap())
            .await
            .unwrap()
            .unwrap();
    let drop = kickoff
        .options
        .iter()
        .find(|o| o.effect == "dropped")
        .unwrap()
        .id;
    let app = crate::api::router(s.api.clone());
    call(
        &app,
        "POST",
        &format!("/api/decisions/{}/choose", kickoff.id),
        Some(json!({"option_id": drop})),
    )
    .await;
    let v = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    assert_eq!(v.state, "dropped");
    assert!(v.team.iter().all(|m| m.state != "convened"));
    assert!(s.db.tasks(s.project).await.unwrap().is_empty());
    let deps = s.db.departments(s.project, Some(n)).await.unwrap();
    let rumbo: Vec<&str> = deps
        .iter()
        .filter(|d| d.source == Source::Rumbo)
        .map(|d| d.key.as_str())
        .collect();
    assert!(
        rumbo.is_empty(),
        "{rumbo:?} {:?}",
        v.team
            .iter()
            .map(|m| (&m.department, &m.state))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn a_request_that_does_not_fit_the_week_warns_and_waits() {
    let fake = Fake::new(|_, _| Ok(answer("improvement", "relay")));
    let s = setup("dir-budget", fake).await;
    // Two normal tasks cost 6 USD by default and planning 0.25: 125 % of a 5 USD week.
    s.db.set_setting(None, "usage.weekly_budget_usd", Some(&json!(5.0)))
        .await
        .unwrap();
    let n = hand_over(&s).await;
    run_pending(&s.st, s.project).await;
    let v = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    assert_eq!(v.state, "kickoff");
    assert!(!v.estimate.fits);
    assert_eq!(v.estimate.week_pct.map(f64::round), Some(125.0));
    let kickoff =
        s.db.decision(v.decision_id.unwrap())
            .await
            .unwrap()
            .unwrap();
    assert_eq!(kickoff.kind, "cost");
    assert!(notices(&s).await.contains(&format!(
        "budget_warn|1|{}|125|Web de la panadería",
        kickoff.id
    )));
}

#[tokio::test]
async fn the_estimate_uses_this_projects_finished_tasks_once_there_are_enough() {
    let fake = Fake::new(|_, _| Ok(answer("improvement", "relay")));
    let s = setup("dir-costs", fake).await;
    let ids =
        s.db.file_tasks(
            s.project,
            "",
            &(0..3)
                .map(|i| crate::work::NewTask {
                    title: format!("Earlier {i}"),
                    objective: "o".into(),
                    size: "normal".into(),
                    ..Default::default()
                })
                .collect::<Vec<_>>(),
            false,
        )
        .await
        .unwrap();
    for id in &ids {
        s.db.add_run(Run {
            project_id: s.project,
            task_id: Some(*id),
            role: "starling".into(),
            cost_usd: 1.5,
            ok: true,
            started_at: now_ms(),
            ..Default::default()
        })
        .await
        .unwrap();
        s.db.set_task_state(*id, "done").await.unwrap();
    }
    let n = hand_over(&s).await;
    run_pending(&s.st, s.project).await;
    let v = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    assert_eq!(v.estimate.basis, "project");
    assert!((v.estimate.usd - 3.25).abs() < 1e-9);
}

#[tokio::test]
async fn a_stopped_or_limited_project_calls_nobody() {
    let fake = Fake::new(|_, _| Ok(answer("improvement", "relay")));
    let s = setup("dir-gates", fake.clone()).await;
    hand_over(&s).await;
    // No director: the job waits.
    assert_eq!(run_pending(&s.api, s.project).await, Gate::NoDirector);
    // Stopped.
    s.db.set_autorun(Some(s.project), false).await.unwrap();
    assert_eq!(run_pending(&s.st, s.project).await, Gate::Paused);
    s.db.set_autorun(Some(s.project), true).await.unwrap();
    // The provider's limit.
    crate::usage::hit(&s.st.limits, "claude", "usage limit reached", now_ms());
    assert!(matches!(
        run_pending(&s.st, s.project).await,
        Gate::Limit(_)
    ));
    s.st.limits.lock().unwrap().clear();
    // Over the project's cap: a weekly budget all spent already.
    s.db.set_setting(None, "usage.weekly_budget_usd", Some(&json!(1.0)))
        .await
        .unwrap();
    s.db.add_run(Run {
        project_id: s.project,
        role: "lead".into(),
        cost_usd: 5.0,
        ok: true,
        started_at: now_ms(),
        ..Default::default()
    })
    .await
    .unwrap();
    assert!(matches!(run_pending(&s.st, s.project).await, Gate::Cap(_)));
    assert!(fake.calls().is_empty());
    let job = s.db.next_job(s.project).await.unwrap().unwrap();
    assert_eq!(job.attempts, 0);
}

#[tokio::test]
async fn a_limit_during_a_call_keeps_the_job_for_later() {
    let fake = Fake::new(|_, _| Err(CallError::Limit("Claude AI usage limit reached".into())));
    let s = setup("dir-limit", fake.clone()).await;
    hand_over(&s).await;
    assert!(matches!(
        run_pending(&s.st, s.project).await,
        Gate::Limit(_)
    ));
    assert!(matches!(
        run_pending(&s.st, s.project).await,
        Gate::Limit(_)
    ));
    assert_eq!(
        fake.calls().len(),
        1,
        "the second try waited without calling"
    );
    let job = s.db.next_job(s.project).await.unwrap().unwrap();
    assert_eq!(job.attempts, 0);
}

#[tokio::test]
async fn stopping_the_project_stops_a_running_call_and_keeps_the_job() {
    let fake = Arc::new(Fake {
        script: Box::new(|_, _| Ok(answer("improvement", "relay"))),
        calls: Mutex::default(),
        delay: Duration::from_millis(2_600),
    });
    let s = setup("dir-stop", fake.clone()).await;
    hand_over(&s).await;
    let db = s.db.clone();
    let project = s.project;
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        db.set_autorun(Some(project), false).await.unwrap();
    });
    assert_eq!(run_pending(&s.st, s.project).await, Gate::Paused);
    assert!(s.db.plan_view(s.project, 1).await.unwrap().is_none());
    assert!(s.db.next_job(s.project).await.unwrap().is_some());
}

#[tokio::test]
async fn two_failures_give_the_codes_own_plan_so_work_still_flows() {
    let fake = Fake::new(|_, _| Err(CallError::Failed("boom".into())));
    let s = setup("dir-fallback", fake.clone()).await;
    let n = hand_over(&s).await;
    assert_eq!(run_pending(&s.st, s.project).await, Gate::Idle);
    assert_eq!(fake.calls().len(), MAX_ATTEMPTS as usize);
    let v = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    assert_eq!(v.state, "fallback");
    let tasks = s.db.tasks(s.project).await.unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].department, "engineering");
    assert!(tasks[0].objective.contains(WORDS));
    assert!(
        notices(&s)
            .await
            .contains(&"direction_failed|1|Web de la panadería".to_owned())
    );
    assert!(s.db.next_job(s.project).await.unwrap().is_none());
}

#[tokio::test]
async fn an_unusable_answer_is_asked_again_once() {
    let fake = Fake::new(|_, n| {
        if n == 1 {
            let mut a = answer("improvement", "relay");
            a["tasks"] = json!([]);
            Ok(a)
        } else {
            Ok(answer("improvement", "relay"))
        }
    });
    let s = setup("dir-correct", fake.clone()).await;
    let n = hand_over(&s).await;
    run_pending(&s.st, s.project).await;
    assert_eq!(fake.count("direction"), 2);
    let o = open(fake.calls()[1].message.text()).unwrap();
    assert_eq!(o.block("unusable"), Some(Unusable::NoTask.reason()));
    assert_eq!(
        s.db.plan_view(s.project, n).await.unwrap().unwrap().state,
        "filed"
    );
}

#[tokio::test]
async fn specialists_are_asked_once_and_their_answers_kept() {
    let fake = Fake::new(|c, n| match &c.seat {
        Seat::Specialist(..) => {
            Ok(json!({"answer": "Stripe works in Spain", "evidence": "Its docs"}))
        }
        _ if n == 1 => {
            let mut a = answer("improvement", "relay");
            a["consult"] = json!([
                {"department": "engineering", "specialty": "payments", "question": "Which provider?"},
                {"department": "service", "specialty": "x", "question": "Not a department Rumbo may ask"}
            ]);
            Ok(a)
        }
        _ => {
            let mut a = answer("improvement", "relay");
            a["decisions"][0]["basis"] = json!("specialist");
            a["consult"] = json!([{"department": "engineering", "specialty": "payments", "question": "Again?"}]);
            Ok(a)
        }
    });
    let s = setup("dir-consult", fake.clone()).await;
    let n = hand_over(&s).await;
    run_pending(&s.st, s.project).await;
    assert_eq!(
        fake.count("specialist"),
        1,
        "asked once, and never for Customer service"
    );
    assert_eq!(fake.count("direction"), 2);
    let v = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    assert!(v.consulted);
    assert_eq!(v.consults.len(), 1);
    assert_eq!(v.consults[0].answer, "Stripe works in Spain");
    assert_eq!(v.decisions[0].basis, "specialist");
    let spec = fake
        .calls()
        .into_iter()
        .find(|c| c.seat.role() == "specialist")
        .unwrap();
    assert_eq!(
        (spec.model.as_str(), spec.effort.as_str()),
        ("sonnet", "medium")
    );
    let o = open(spec.message.text()).unwrap();
    assert_eq!(o.block("question"), Some("Which provider?"));
}

#[tokio::test]
async fn finished_work_releases_its_head_and_warns_once_when_over_the_estimate() {
    let fake = Fake::new(|_, _| Ok(answer("improvement", "relay")));
    let s = setup("dir-release", fake).await;
    let n = hand_over(&s).await;
    run_pending(&s.st, s.project).await;
    let v = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    let tasks = s.db.tasks(s.project).await.unwrap();
    let design = tasks.iter().find(|t| t.department == "uiux").unwrap().id;
    // The request spent far more than its estimate.
    s.db.add_run(Run {
        project_id: s.project,
        task_id: Some(design),
        role: "starling".into(),
        cost_usd: 50.0,
        ok: true,
        started_at: now_ms(),
        ..Default::default()
    })
    .await
    .unwrap();
    s.db.set_task_state(design, "done").await.unwrap();
    after_task(&s.st, design).await;
    after_task(&s.st, design).await;
    let after = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    let state = |k: &str| {
        after
            .team
            .iter()
            .find(|m| m.department == k)
            .unwrap()
            .state
            .clone()
    };
    assert_eq!(state("uiux"), "dismissed");
    assert_eq!(state("engineering"), "convened");
    assert_eq!(after.state, "filed");
    let deps = s.db.departments(s.project, Some(n)).await.unwrap();
    assert!(deps.iter().find(|d| d.key == "uiux").unwrap().source != Source::Rumbo);
    assert_eq!(
        deps.iter().find(|d| d.key == "engineering").unwrap().source,
        Source::Rumbo
    );
    let warned: Vec<String> = notices(&s)
        .await
        .into_iter()
        .filter(|b| b.starts_with("budget_over|"))
        .collect();
    assert_eq!(warned, ["budget_over|1|Web de la panadería"]);
    assert_eq!(v.version, after.version);
}

#[tokio::test]
async fn the_owner_switching_a_department_on_a_planned_request_plans_it_again() {
    let fake = Fake::new(|_, _| Ok(answer("improvement", "relay")));
    let s = setup("dir-team", fake.clone()).await;
    let n = hand_over(&s).await;
    run_pending(&s.st, s.project).await;
    let app = crate::api::router(s.api.clone());
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/api/projects/{}/departments/art", s.project),
        Some(json!({"active": true, "request": n})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let job = s.db.next_job(s.project).await.unwrap().expect("a replan");
    assert!(job.note.contains("art"));
    run_pending(&s.st, s.project).await;
    let v = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    assert_eq!(v.version, 2);
    // The owner asked for it: it is convened even though Rumbo left it out.
    assert!(
        v.team
            .iter()
            .any(|m| m.department == "art" && m.state == "convened")
    );
}

/// A board post between two pieces whose title, body and bar all carry `POST-`.
async fn board_post(
    s: &Setup,
    kind: &str,
    from: (&str, i64),
    to: (&str, i64),
    reply_to: Option<i64>,
) -> i64 {
    crate::board::testing::post(
        &s.db.pool,
        s.project,
        kind,
        (from.0, Some(from.1)),
        (to.0, Some(to.1)),
        reply_to,
        &format!("POST-TITLE-{kind}"),
        &format!("POST-BODY-{kind}"),
        &format!("POST-DONE-{kind}"),
    )
    .await
}

#[tokio::test]
async fn rumbo_reads_what_a_head_made_of_a_piece_and_never_the_board() {
    let fake = Fake::new(|_, _| Ok(answer("improvement", "relay")));
    let s = setup("dir-board-levels", fake.clone()).await;
    let n = hand_over(&s).await;
    run_pending(&s.st, s.project).await;
    let tasks = s.db.tasks(s.project).await.unwrap();
    let design = tasks.iter().find(|t| t.department == "uiux").unwrap().id;
    let build = tasks
        .iter()
        .find(|t| t.department == "engineering")
        .unwrap()
        .id;
    s.db.set_task_state(design, "done").await.unwrap();
    sqlx::query(
        "INSERT INTO head_plans(piece_id, batch, department, summary, settled, created_at)
         VALUES (?, 1, 'uiux', 'HEAD-SUMMARY-KEPT', '', 0)",
    )
    .bind(design)
    .execute(&s.db.pool)
    .await
    .unwrap();
    // The board between the two pieces of the request: an ask, and the delivery that answers it.
    let ask = board_post(&s, "ask", ("uiux", design), ("engineering", build), None).await;
    board_post(
        &s,
        "delivery",
        ("engineering", build),
        ("uiux", design),
        Some(ask),
    )
    .await;
    let request: Option<i64> = sqlx::query_scalar("SELECT request_id FROM tasks WHERE id = ?")
        .bind(design)
        .fetch_one(&s.db.pool)
        .await
        .unwrap();
    let posted: Vec<Option<i64>> = sqlx::query_scalar("SELECT request_id FROM board_posts")
        .fetch_all(&s.db.pool)
        .await
        .unwrap();
    assert!(request.is_some());
    assert!(
        posted.len() >= 2 && posted.iter().all(|r| *r == request),
        "{posted:?}"
    );

    let app = crate::api::router(s.api.clone());
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/api/projects/{}/departments/art", s.project),
        Some(json!({"active": true, "request": n})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    run_pending(&s.st, s.project).await;
    let replan = fake.calls().last().unwrap().clone();
    let text = replan.message.text();
    let o = open(text).expect("sealed");
    assert_eq!(
        o.all("done_work"),
        ["Pantallas sencillas [done] (uiux): HEAD-SUMMARY-KEPT"]
    );
    assert!(!text.contains("POST-"), "Rumbo reads no board post");
    for label in o.labels() {
        assert!(!label.starts_with("board_"), "Rumbo reads «{label}»");
    }
}

#[test]
fn call_keys_never_meet_a_lead_or_a_task() {
    assert!(direction_key(1, 0) < -1_000_000_000);
    assert_ne!(direction_key(1, 63), direction_key(2, 0));
    assert_eq!(direction_key(1, 99), direction_key(1, 63));
}

#[test]
fn free_text_never_adds_a_field_to_a_notice() {
    let title = notice_part("Web | tienda || y\r\n más|cosas");
    assert_eq!(title, "Web / tienda // y más/cosas");
    let body = format!("kickoff|1|7|{title}");
    assert_eq!(body.split('|').count(), 4);
}

#[tokio::test]
async fn the_estimate_costs_a_piece_with_its_work_orders_as_one_task() {
    let fake = Fake::new(|_, _| Ok(answer("improvement", "relay")));
    let s = setup("dir-costs-orders", fake).await;
    let pieces =
        s.db.file_tasks(
            s.project,
            "",
            &(0..3)
                .map(|i| crate::work::NewTask {
                    title: format!("Earlier {i}"),
                    objective: "o".into(),
                    size: "normal".into(),
                    ..Default::default()
                })
                .collect::<Vec<_>>(),
            false,
        )
        .await
        .unwrap();
    for piece in &pieces {
        // The head's call costs a quarter, its order a dollar and a quarter: 1.5 for the piece, as before.
        let order: i64 = sqlx::query_scalar(
            "INSERT INTO tasks(project_id, parent_id, title, objective, department, created_by, stage, state,
                               size, created_at, updated_at, state_changed_at)
             VALUES (?, ?, 'Order', 'o', 'engineering', 'head', 'done', 'done', 'normal', 0, 0, ?) RETURNING id",
        )
        .bind(s.project)
        .bind(piece)
        .bind(now_ms())
        .fetch_one(&s.db.pool)
        .await
        .unwrap();
        for (task, cost, role) in [(*piece, 0.25, "head"), (order, 1.25, "starling")] {
            s.db.add_run(Run {
                project_id: s.project,
                task_id: Some(task),
                role: role.into(),
                cost_usd: cost,
                ok: true,
                started_at: now_ms(),
                ..Default::default()
            })
            .await
            .unwrap();
        }
        s.db.set_task_state(*piece, "done").await.unwrap();
    }
    let costs = s.db.size_costs(s.project).await.unwrap();
    assert_eq!(costs.len(), 3, "the orders are not tasks of their own");
    assert!(
        costs
            .iter()
            .all(|(_, size, usd)| size == "normal" && (usd - 1.5).abs() < 1e-9),
        "{costs:?}"
    );
    let n = hand_over(&s).await;
    run_pending(&s.st, s.project).await;
    let v = s.db.plan_view(s.project, n).await.unwrap().unwrap();
    assert_eq!(v.estimate.basis, "project");
    assert!((v.estimate.usd - 3.25).abs() < 1e-9, "{}", v.estimate.usd);
}
