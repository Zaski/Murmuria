//! Work orders end to end: a head writes them, starlings run them, a department keeps its own lessons. The pure
//! rules are tested in `fit`; here the scripted worker stands in for the agents.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::fit::{self, HeadAnswer, Order, OrderAnswer};
use super::prompt::{HEAD_BLOCKS, STARLING_BLOCKS, head_message, starling_message};
use super::{HeadOut, NewOrders, OrderStore, ReportOut};
use crate::claude::Reply;
use crate::db::now_ms;
use crate::envelope::open;
use crate::pipeline::tests::{
    Scripted, add_task, approve, first_order, mirrored, orders_of, proven_finding, published,
    settle, setup, sh, starling_runs, task_notices, writes_tip,
};
use crate::pipeline::{PipelineStore, ReviewOut};
use crate::work::{NewTask, WorkStore};

fn reply() -> Reply {
    Reply {
        model: "test".into(),
        ..Default::default()
    }
}

fn answer(summary: &str, orders: Vec<OrderAnswer>) -> HeadOut {
    HeadOut {
        answer: HeadAnswer {
            summary: summary.into(),
            orders,
            ..Default::default()
        },
        reply: reply(),
    }
}

fn change(title: &str, what: &str) -> OrderAnswer {
    OrderAnswer {
        title: title.into(),
        what: what.into(),
        done_when: "It is done".into(),
        delivers: "change".into(),
        ..Default::default()
    }
}

/// A checked order for the store tests, straight from the rules.
fn stored(position: i64, title: &str) -> Order {
    Order {
        position,
        title: title.into(),
        specialty: "implementation".into(),
        starlings: 1,
        formation: "solo".into(),
        rounds: 3,
        model: "sonnet".into(),
        models: vec!["sonnet".into()],
        effort: "auto".into(),
        location: "remote".into(),
        what: "Do it".into(),
        done_when: "Done".into(),
        bar: "Done".into(),
        delivers: "change".into(),
        size: "small".into(),
        ..Default::default()
    }
}

async fn count(st: &crate::api::AppState<crate::db::Sqlite>, sql: &'static str, id: i64) -> i64 {
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(&st.store.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_head_writes_a_report_and_a_change_and_the_starlings_work_from_their_orders() {
    let inputs = Arc::new(Mutex::new(Vec::<(
        i64,
        Vec<(String, String, String)>,
        String,
        String,
    )>::new()));
    let seen = inputs.clone();
    let mut worker = Scripted::new(
        Box::new(move |n, i| {
            seen.lock().unwrap().push((
                i.task_id,
                i.inputs.clone(),
                i.model.clone(),
                i.effort.clone(),
            ));
            writes_tip(n, i)
        }),
        Box::new(|_, _| approve()),
    );
    worker.report = Box::new(|_, i| {
        assert_eq!(i.order.delivers, "report");
        Ok(ReportOut {
            summary: "Read the code".into(),
            delivery: "Plan: print the tip with two decimals".into(),
            reply: reply(),
            ..Default::default()
        })
    });
    worker.head = Box::new(|_, _| {
        Ok(answer(
            "First read, then build",
            vec![
                OrderAnswer {
                    specialty: "architecture".into(),
                    model: "sonnet".into(),
                    effort: "low".into(),
                    delivers: "report".into(),
                    size: "small".into(),
                    ..change("Study the code", "Read the code and write the plan")
                },
                OrderAnswer {
                    specialty: "implementation".into(),
                    model: "opus".into(),
                    effort: "high".into(),
                    songs: vec!["engineering.clean_code".into()],
                    files: vec!["tip.cr".into()],
                    size: "normal".into(),
                    after: vec![1],
                    ..change("Build it", "Write the tip calculator from the plan")
                },
            ],
        ))
    });
    let (st, repo, p, t, dir) = setup("orders-two", worker, "normal").await;
    let done = settle(&st, t).await;
    assert_eq!(
        (done.state.as_str(), done.stage.as_str()),
        ("done", "done"),
        "{}",
        done.outcome
    );

    let piece = st.store.task(t).await.unwrap().unwrap();
    assert_eq!(
        piece.department, "engineering",
        "a piece with none belongs to engineering"
    );
    assert!(piece.plan.contains(&format!("W-{t}.1")) && piece.plan.contains(&format!("W-{t}.2")));
    let orders = orders_of(&st, t).await;
    assert_eq!(orders.len(), 2);
    for o in &orders {
        assert_eq!(o.parent_id, Some(t));
        assert_eq!(o.request_id, piece.request_id);
        assert_eq!(o.department, "engineering");
        assert_eq!(o.created_by, "head");
        assert_eq!(o.request, "", "an order carries no words of the owner");
        assert_eq!(o.state, "done");
    }
    let (report, build) = (&orders[0], &orders[1]);
    assert_eq!(
        st.store.unmet_dependencies(build.id).await.unwrap(),
        Vec::<i64>::new()
    );
    let deps: Vec<i64> =
        sqlx::query_scalar("SELECT depends_on FROM task_dependencies WHERE task_id = ?")
            .bind(build.id)
            .fetch_all(&st.store.pool)
            .await
            .unwrap();
    assert_eq!(deps, [report.id], "the change waits for the report");

    let wo = st.store.work_order(build.id).await.unwrap().unwrap();
    assert_eq!(wo.code, format!("W-{t}.2"));
    assert_eq!(
        (
            wo.specialty.as_str(),
            wo.model.as_str(),
            wo.effort.as_str(),
            wo.location.as_str()
        ),
        ("implementation", "opus", "high", "remote")
    );
    assert_eq!(wo.songs, ["engineering.clean_code"]);
    assert_eq!(wo.files, ["tip.cr"]);
    assert_eq!(wo.head, "Bit", "the head's name comes from its department");
    let wr = st.store.work_order(report.id).await.unwrap().unwrap();
    assert_eq!(wr.delivery, "Plan: print the tip with two decimals");

    // The change was given the report, and its own model and effort.
    let seen = inputs.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "the report is a report call, not a build");
    assert_eq!(seen[0].0, build.id);
    assert_eq!(
        seen[0].1,
        [(
            format!("W-{t}.1"),
            "Study the code".to_owned(),
            "Plan: print the tip with two decimals".to_owned()
        )]
    );
    assert_eq!((seen[0].2.as_str(), seen[0].3.as_str()), ("opus", "high"));
    let runs = starling_runs(&st, p).await;
    let run = runs
        .iter()
        .find(|r| r.task_id == build.id)
        .expect("the change ran");
    assert_eq!((run.model.as_str(), run.effort.as_str()), ("opus", "high"));
    let run = runs
        .iter()
        .find(|r| r.task_id == report.id)
        .expect("the report ran");
    assert_eq!((run.model.as_str(), run.effort.as_str()), ("sonnet", "low"));

    // One branch for the piece, with the change on it; one notice for the piece, none for its orders.
    assert_eq!(
        sh(&repo, &["show", &format!("{}:tip.cr", done.branch)]),
        "puts 0"
    );
    assert!(!done.branch.is_empty());
    assert_eq!(
        task_notices(&st, t).await,
        [format!(
            "task_done|{t}|Calculadora de propinas|{}",
            done.branch
        )]
    );
    for o in &orders {
        assert!(task_notices(&st, o.id).await.is_empty());
    }
    assert!(
        done.outcome.contains(&format!("W-{t}.2")),
        "{}",
        done.outcome
    );

    // The old fixed stages are gone from the history.
    let roles: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT role FROM runs WHERE project_id = ?")
            .bind(p)
            .fetch_all(&st.store.pool)
            .await
            .unwrap();
    for gone in ["product_head", "architect", "briefer", "builder"] {
        assert!(!roles.iter().any(|r| r == gone), "{gone} ran: {roles:?}");
    }
    assert!(roles.iter().any(|r| r == "head") && roles.iter().any(|r| r == "starling"));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn an_order_with_one_round_goes_to_its_head_after_one_failed_review() {
    let mut worker = Scripted::new(
        Box::new(writes_tip),
        Box::new(|_, _| {
            Ok(ReviewOut {
                approve: false,
                findings: vec![proven_finding("major", "round to cents")],
                summary: "no".into(),
                reply: Reply::default(),
            })
        }),
    );
    worker.head = Box::new(|_, i| {
        let mut h = mirrored(0, i);
        h.answer.orders[0].rounds = 1;
        Ok(h)
    });
    let (st, _repo, p, t, dir) = setup("orders-rounds", worker, "normal").await;
    settle(&st, t).await;
    // The head rules at the cap (this one drops it): the order never stops blocked.
    let dropped = first_order(&st, t).await;
    assert_eq!(dropped.state, "cancelled");
    assert_eq!(dropped.outcome, "the head chose drop");
    assert_eq!(
        starling_runs(&st, p).await.len(),
        1,
        "one build, no second try"
    );
    let order = st.store.work_order(dropped.id).await.unwrap().unwrap();
    assert_eq!(order.rounds, 1);
    assert_eq!(order.verdict, "drop");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn an_order_is_stored_only_while_its_piece_is_working_and_with_its_limits() {
    let worker = Scripted::new(Box::new(writes_tip), Box::new(|_, _| approve()));
    let (st, _repo, p, t, dir) = setup("orders-save", worker, "small").await;
    let new = |orders: &[Order]| {
        let orders = orders.to_vec();
        let store = st.store.clone();
        async move {
            store
                .save_orders(NewOrders {
                    piece_id: t,
                    department: "engineering",
                    summary: "Plan",
                    settled: &[],
                    plan_text: "Plan",
                    orders: &orders,
                })
                .await
        }
    };
    let tasks = |st: &crate::api::AppState<crate::db::Sqlite>| {
        let pool = st.store.pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM tasks WHERE parent_id IS NOT NULL")
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    // Not claimed: the piece is not working, so nothing is stored.
    assert_eq!(new(&[stored(1, "A")]).await.unwrap(), None);
    st.store
        .claim_task(p, now_ms(), Some(t), &[])
        .await
        .unwrap()
        .unwrap();
    // The database refuses what the rules would have changed: four rounds, two starlings in a solo.
    let mut bad = stored(1, "A");
    bad.rounds = 4;
    assert!(new(&[stored(1, "A"), bad]).await.is_err());
    let mut bad = stored(1, "A");
    bad.starlings = 2;
    assert!(new(&[bad]).await.is_err());
    let mut bad = stored(1, "A");
    bad.formation = "swarm".into();
    assert!(new(&[bad]).await.is_err());
    assert_eq!(tasks(&st).await, 0, "a refused list leaves nothing behind");
    // The owner cancels the piece while its head writes: nothing is stored.
    st.store.set_task_state(t, "cancelled").await.unwrap();
    assert_eq!(new(&[stored(1, "A")]).await.unwrap(), None);
    assert_eq!(tasks(&st).await, 0);
    assert_eq!(
        count(
            &st,
            "SELECT count(*) FROM work_orders WHERE piece_id = ?",
            t
        )
        .await,
        0
    );
    assert_eq!(
        count(&st, "SELECT count(*) FROM head_plans WHERE piece_id = ?", t).await,
        0
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_piece_waiting_for_its_orders_is_not_claimed_and_ends_with_the_last_of_them() {
    let worker = Scripted::new(Box::new(writes_tip), Box::new(|_, _| approve()));
    let (st, _repo, p, t, dir) = setup("orders-finish", worker, "small").await;
    st.store
        .claim_task(p, now_ms(), Some(t), &[])
        .await
        .unwrap()
        .unwrap();
    let ids = st
        .store
        .save_orders(NewOrders {
            piece_id: t,
            department: "engineering",
            summary: "Two orders",
            settled: &["Chose the plain way".to_owned()],
            plan_text: "Two orders",
            orders: &[stored(1, "First"), stored(2, "Second")],
        })
        .await
        .unwrap()
        .unwrap();
    let piece = st.store.task(t).await.unwrap().unwrap();
    assert_eq!(
        (piece.state.as_str(), piece.stage.as_str()),
        ("todo", "ordered")
    );
    assert_eq!(st.store.head_summaries(0).await.unwrap().len(), 0);
    // The scheduler picks an order, never the piece that waits for them.
    let claimed = st
        .store
        .claim_task(p, now_ms(), None, &[])
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.id, ids[0]);
    st.store.set_task_state(ids[0], "done").await.unwrap();
    assert_eq!(
        st.store
            .finish_piece(t, None)
            .await
            .unwrap()
            .map(|x| x.0.id),
        None,
        "one is still open"
    );
    let claimed = st
        .store
        .claim_task(p, now_ms(), None, &[])
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.id, ids[1]);
    st.store.set_task_state(ids[1], "cancelled").await.unwrap();
    let (ended, _) = st
        .store
        .finish_piece(t, None)
        .await
        .unwrap()
        .expect("the last order ended");
    assert_eq!(ended.state, "done", "one done order is enough");
    assert!(
        ended.outcome.contains(&format!("W-{t}.1")) && !ended.outcome.contains(&format!("W-{t}.2"))
    );
    assert_eq!(
        st.store
            .finish_piece(t, None)
            .await
            .unwrap()
            .map(|x| x.0.id),
        None,
        "it ends once"
    );
    assert!(
        st.store
            .claim_task(p, now_ms(), None, &[])
            .await
            .unwrap()
            .is_none()
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_piece_whose_orders_are_all_cancelled_is_cancelled() {
    let worker = Scripted::new(Box::new(writes_tip), Box::new(|_, _| approve()));
    let (st, _repo, p, t, dir) = setup("orders-cancelled", worker, "small").await;
    let o = crate::pipeline::tests::write_order(&st, p, t).await;
    st.store.set_task_state(o, "cancelled").await.unwrap();
    let (ended, _) = st.store.finish_piece(t, None).await.unwrap().unwrap();
    assert_eq!(
        (ended.state.as_str(), ended.stage.as_str()),
        ("cancelled", "cancelled")
    );
    assert_eq!(ended.outcome, "");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_owner_pausing_or_cancelling_a_piece_reaches_its_open_orders() {
    let worker = Scripted::new(Box::new(writes_tip), Box::new(|_, _| approve()));
    let (st, _repo, p, t, dir) = setup("orders-cascade", worker, "small").await;
    st.store
        .claim_task(p, now_ms(), Some(t), &[])
        .await
        .unwrap()
        .unwrap();
    let ids = st
        .store
        .save_orders(NewOrders {
            piece_id: t,
            department: "engineering",
            summary: "Three",
            settled: &[],
            plan_text: "Three",
            orders: &[stored(1, "A"), stored(2, "B"), stored(3, "C")],
        })
        .await
        .unwrap()
        .unwrap();
    st.store.set_task_state(ids[0], "done").await.unwrap();
    st.store
        .claim_task(p, now_ms(), None, &[])
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        st.store.cascade(t, "paused").await.unwrap(),
        [ids[1]],
        "the working one is stopped"
    );
    let state = |id: i64| {
        let store = st.store.clone();
        async move { store.task(id).await.unwrap().unwrap().state }
    };
    assert_eq!(
        (
            state(ids[0]).await,
            state(ids[1]).await,
            state(ids[2]).await
        ),
        ("done".into(), "paused".into(), "paused".into())
    );
    assert!(st.store.cascade(t, "todo").await.unwrap().is_empty());
    assert_eq!(
        (state(ids[1]).await, state(ids[2]).await),
        ("todo".into(), "todo".into())
    );
    st.store.cascade(t, "cancelled").await.unwrap();
    assert_eq!(
        (
            state(ids[0]).await,
            state(ids[1]).await,
            state(ids[2]).await
        ),
        ("done".into(), "cancelled".into(), "cancelled".into())
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn retrying_a_piece_cancels_its_open_orders_and_its_head_writes_a_second_batch() {
    let worker = Scripted::new(Box::new(writes_tip), Box::new(|_, _| approve()));
    let (st, _repo, p, t, dir) = setup("orders-batch", worker, "small").await;
    assert_eq!(settle(&st, t).await.state, "done");
    let first = first_order(&st, t).await;
    st.store.retry_task(t, true).await.unwrap();
    let again = settle(&st, t).await;
    assert_eq!(again.state, "done", "{}", again.outcome);
    let batches: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT batch, position, task_id FROM work_orders WHERE piece_id = ? ORDER BY batch",
    )
    .bind(t)
    .fetch_all(&st.store.pool)
    .await
    .unwrap();
    assert_eq!(batches.len(), 2);
    assert_eq!((batches[0].0, batches[1].0), (1, 2));
    assert!(batches[1].1 > batches[0].1, "codes are never reused");
    assert_eq!(batches[0].2, first.id);
    assert_eq!(
        count(&st, "SELECT count(*) FROM head_plans WHERE piece_id = ?", t).await,
        2,
        "each batch keeps what its head said"
    );
    assert_eq!(
        st.store.head_summaries(0).await.unwrap().len(),
        0,
        "no plan, no summaries"
    );
    let _ = p;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn an_unusable_answer_twice_gives_one_order_the_code_wrote() {
    let texts = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = texts.clone();
    let mut worker = Scripted::new(Box::new(writes_tip), Box::new(|_, _| approve()));
    worker.head = Box::new(move |n, i| {
        seen.lock().unwrap().push(head_message(i).text().to_owned());
        // Nothing to do in any order, and a different summary each time so it is not a repeat.
        Ok(answer(&format!("Nothing {n}"), vec![change("Empty", "")]))
    });
    let (st, _repo, p, t, dir) = setup("orders-fallback", worker, "small").await;
    let done = settle(&st, t).await;
    assert_eq!(done.state, "done", "{}", done.outcome);
    let texts = texts.lock().unwrap().clone();
    assert_eq!(texts.len(), 2, "one corrective call");
    let second = open(&texts[1]).unwrap();
    assert_eq!(second.all("unusable").len(), 1);
    assert!(second.all("unusable")[0].contains("says nothing to do"));
    assert!(open(&texts[0]).unwrap().all("unusable").is_empty());
    let orders = orders_of(&st, t).await;
    assert_eq!(orders.len(), 1);
    let wo = st.store.work_order(orders[0].id).await.unwrap().unwrap();
    assert_eq!(wo.delivers, "change");
    assert_eq!(
        orders[0].objective, "Calcular la propina",
        "the whole piece, as it was filed"
    );
    assert_eq!(wo.rounds, crate::pipeline::MAX_ROUNDS);
    assert_eq!(starling_runs(&st, p).await.len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_question_of_a_head_in_manual_mode_carries_what_it_would_have_settled() {
    let mut worker = Scripted::new(Box::new(writes_tip), Box::new(|_, _| approve()));
    worker.head = Box::new(|n, i| {
        let mut h = mirrored(n, i);
        h.answer.settled = vec!["Use the standard library".into()];
        h.answer.needs_user = "Which currency do the prices use?".into();
        Ok(h)
    });
    let (st, _repo, p, t, dir) = setup("orders-manual", worker, "small").await;
    st.store
        .set_setting(Some(p), "project.mode", Some(&serde_json::json!("manual")))
        .await
        .unwrap();
    let waiting = settle(&st, t).await;
    assert_eq!(waiting.state, "blocked");
    let did = waiting
        .blocked_by_decision
        .expect("the piece waits for the owner");
    let decision = published(&st, did).await;
    assert_eq!(decision.asked_by, "head");
    assert!(
        decision.context.contains("Which currency"),
        "{}",
        decision.context
    );
    assert!(
        decision.context.contains("Use the standard library"),
        "{}",
        decision.context
    );
    assert!(
        orders_of(&st, t).await.is_empty(),
        "nothing is ordered before the owner answers"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn in_autopilot_what_a_head_settles_is_kept_with_the_plan_and_not_asked() {
    let mut worker = Scripted::new(Box::new(writes_tip), Box::new(|_, _| approve()));
    worker.head = Box::new(|n, i| {
        let mut h = mirrored(n, i);
        h.answer.settled = vec!["Use the standard library".into()];
        Ok(h)
    });
    let (st, _repo, _, t, dir) = setup("orders-autopilot", worker, "small").await;
    assert_eq!(settle(&st, t).await.state, "done");
    let settled: String = sqlx::query_scalar("SELECT settled FROM head_plans WHERE piece_id = ?")
        .bind(t)
        .fetch_one(&st.store.pool)
        .await
        .unwrap();
    assert_eq!(settled, "Use the standard library");
    assert!(st.store.decisions(1).await.unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// The piece's words as the owner, Rumbo and the others planted them.
const OWNER_WORDS: &str = "SECRET-OWNER-WORDS";
const RUMBO: &str = "SECRET-RUMBO-ASSIGNMENT";
const SIBLING: &str = "SECRET-SIBLING-ORDER";
const OTHER_LESSON: &str = "SECRET-UIUX-LESSON";
const OWN_LESSON: &str = "Run the formatter before saying done";

#[tokio::test]
async fn a_starling_reads_only_its_order_and_a_head_only_its_assignment_and_its_own_lessons() {
    let heads = Arc::new(Mutex::new(Vec::<(i64, String)>::new()));
    let starlings = Arc::new(Mutex::new(Vec::<(i64, String)>::new()));
    let (h, s) = (heads.clone(), starlings.clone());
    let mut worker = Scripted::new(
        Box::new(move |n, i| {
            s.lock()
                .unwrap()
                .push((i.task_id, starling_message(i).text().to_owned()));
            writes_tip(n, i)
        }),
        Box::new(|_, _| approve()),
    );
    worker.head = Box::new(move |n, i| {
        h.lock()
            .unwrap()
            .push((i.piece.id, head_message(i).text().to_owned()));
        if i.piece.title == "Calculadora de propinas" {
            Ok(answer(
                "Two parts",
                vec![
                    change("Part A", "Write the tip calculator"),
                    change("Part B", &format!("Write the notes. {SIBLING}")),
                ],
            ))
        } else {
            Ok(mirrored(n, i))
        }
    });
    let (st, _repo, p, t, dir) = setup("orders-levels", worker, "small").await;
    sqlx::query("UPDATE tasks SET request = ?, objective = objective || ? || ? WHERE id = ?")
        .bind(OWNER_WORDS)
        .bind(crate::direction::plan::FROM_DIRECTION)
        .bind(format!("p1, engineering): {RUMBO}"))
        .bind(t)
        .execute(&st.store.pool)
        .await
        .unwrap();
    st.store
        .add_lessons(p, "engineering", None, &[OWN_LESSON.to_owned()])
        .await
        .unwrap();
    st.store
        .add_lessons(p, "uiux", None, &[OTHER_LESSON.to_owned()])
        .await
        .unwrap();
    // A piece in another department, and one that waits for the first.
    st.store
        .file_tasks(
            p,
            "Pantalla",
            &[NewTask {
                title: "UNRELATED-UIUX-PIECE".into(),
                objective: "Draw".into(),
                done_when: "Drawn".into(),
                size: "small".into(),
                department: "uiux".into(),
                ..Default::default()
            }],
            false,
        )
        .await
        .unwrap();
    let after = add_task(&st, p, "Después", vec![t]).await;

    assert_eq!(settle(&st, t).await.state, "done");
    let orders = orders_of(&st, t).await;
    assert_eq!(orders.len(), 2);

    // The starlings: their order, their department's lessons, nothing of the request or the others.
    let sent = starlings.lock().unwrap().clone();
    assert_eq!(sent.len(), 2);
    for (id, text) in &sent {
        let o = open(text).expect("sealed");
        for secret in [
            OWNER_WORDS,
            RUMBO,
            OTHER_LESSON,
            "UNRELATED-UIUX-PIECE",
            "Una calculadora de propinas",
        ] {
            assert!(!text.contains(secret), "order {id} reads {secret}");
        }
        for label in o.labels() {
            assert!(
                STARLING_BLOCKS.contains(&label),
                "a starling reads «{label}»"
            );
        }
        assert_eq!(o.all("lesson"), [OWN_LESSON]);
        assert!(
            o.block("do").is_some()
                && o.block("done_when").is_some()
                && o.block("work_order").is_some()
        );
    }
    let (a, b) = (
        sent.iter().find(|(id, _)| *id == orders[0].id).unwrap(),
        sent.iter().find(|(id, _)| *id == orders[1].id).unwrap(),
    );
    assert!(!a.1.contains(SIBLING), "an order never reads its sibling");
    assert!(b.1.contains(SIBLING), "it reads its own words");

    // The head: its assignment (with Rumbo's words), the owner's words, its department's lessons, no others'.
    let head = heads
        .lock()
        .unwrap()
        .iter()
        .find(|(id, _)| *id == t)
        .cloned()
        .unwrap()
        .1;
    let o = open(&head).expect("sealed");
    for label in o.labels() {
        assert!(HEAD_BLOCKS.contains(&label), "a head reads «{label}»");
    }
    assert!(
        head.contains(RUMBO) && head.contains(OWNER_WORDS) && head.contains("Calcular la propina")
    );
    assert_eq!(o.all("lesson"), [OWN_LESSON]);
    assert!(!head.contains(OTHER_LESSON) && !head.contains("UNRELATED-UIUX-PIECE"));

    // The head of a piece that waits for another reads what that one delivered.
    assert_eq!(settle(&st, after).await.state, "done");
    let head = heads
        .lock()
        .unwrap()
        .iter()
        .find(|(id, _)| *id == after)
        .cloned()
        .unwrap()
        .1;
    let o = open(&head).unwrap();
    let delivered = o.all("board_delivery");
    assert_eq!(delivered.len(), 1, "{delivered:?}");
    assert!(
        delivered[0].contains("Calculadora de propinas")
            && delivered[0].contains(&format!("W-{t}.1"))
    );
    assert!(
        !head.contains(OTHER_LESSON)
            && !head.contains("UNRELATED-UIUX-PIECE")
            && !head.contains(SIBLING)
    );
    assert!(
        !head.contains(OWNER_WORDS),
        "the owner's words belong to their own piece"
    );

    // Trina reads the plan's lines, which hold no order.
    let lines = crate::direction::DirectionStore::plan_lines(&st.store, p, 8)
        .await
        .unwrap();
    for l in lines {
        assert!(!l.contains(SIBLING) && !l.contains("W-"), "{l}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_department_keeps_its_own_lessons_and_only_its_head_and_starlings_read_them() {
    let seen = Arc::new(Mutex::new(Vec::<(String, String, Vec<String>)>::new()));
    let (hs, ss, cs) = (seen.clone(), seen.clone(), seen.clone());
    let mut worker = Scripted::new(
        Box::new(move |n, i| {
            ss.lock()
                .unwrap()
                .push(("starling".into(), i.order.code.clone(), i.lessons.clone()));
            writes_tip(n, i)
        }),
        Box::new(|_, _| approve()),
    );
    worker.head = Box::new(move |n, i| {
        hs.lock()
            .unwrap()
            .push(("head".into(), i.piece.department.clone(), i.lessons.clone()));
        Ok(mirrored(n, i))
    });
    worker.remember = Box::new(move |_, i| {
        cs.lock().unwrap().push((
            format!("coach {}", i.task.department),
            String::new(),
            i.lessons.clone(),
        ));
        Ok(crate::pipeline::RememberOut {
            lessons: vec![format!("Learned in {}", i.task.department)],
            reply: reply(),
        })
    });
    let (st, _repo, p, t, dir) = setup("orders-memory", worker, "normal").await;
    st.store
        .add_lessons(p, "engineering", None, &["ENG-LESSON".to_owned()])
        .await
        .unwrap();
    st.store
        .add_lessons(p, "uiux", None, &["UIUX-LESSON".to_owned()])
        .await
        .unwrap();
    st.store
        .file_tasks(
            p,
            "Pantalla",
            &[NewTask {
                title: "Pantalla".into(),
                objective: "Draw".into(),
                done_when: "Drawn".into(),
                size: "normal".into(),
                department: "uiux".into(),
                ..Default::default()
            }],
            false,
        )
        .await
        .unwrap();
    let ui = st
        .store
        .tasks(p)
        .await
        .unwrap()
        .into_iter()
        .find(|x| x.title == "Pantalla")
        .unwrap()
        .id;
    assert_eq!(settle(&st, t).await.state, "done");
    assert_eq!(settle(&st, ui).await.state, "done");
    // The coach runs after the order is done: give it a moment.
    for _ in 0..100 {
        if st
            .store
            .lessons(p, Some("uiux"), false, 100)
            .await
            .unwrap()
            .len()
            == 2
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let seen = seen.lock().unwrap().clone();
    assert_eq!(
        seen.len(),
        6,
        "a head, a starling and a coach for each department: {seen:?}"
    );
    for (who, dept, lessons) in &seen {
        let ui = who.contains("uiux")
            || dept == "uiux"
            || who == "starling" && lessons == &["UIUX-LESSON"];
        let expected = if ui {
            vec!["UIUX-LESSON"]
        } else {
            vec!["ENG-LESSON"]
        };
        assert_eq!(lessons, &expected, "{who} {dept}");
    }
    let mut starlings: Vec<_> = seen
        .iter()
        .filter(|s| s.0 == "starling")
        .map(|s| s.2.clone())
        .collect();
    starlings.sort();
    assert_eq!(
        starlings,
        [
            vec!["ENG-LESSON".to_owned()],
            vec!["UIUX-LESSON".to_owned()]
        ]
    );
    let eng = st
        .store
        .lessons(p, Some("engineering"), false, 100)
        .await
        .unwrap();
    let ui = st.store.lessons(p, Some("uiux"), false, 100).await.unwrap();
    let texts = |l: &[crate::pipeline::Lesson]| {
        let mut t: Vec<String> = l.iter().map(|x| x.text.clone()).collect();
        t.sort();
        t
    };
    assert_eq!(texts(&eng), ["ENG-LESSON", "Learned in engineering"]);
    assert_eq!(texts(&ui), ["Learned in uiux", "UIUX-LESSON"]);
    assert!(
        eng.iter().all(|l| l.department == "engineering")
            && ui.iter().all(|l| l.department == "uiux")
    );
    assert_eq!(
        st.store.lessons(p, None, false, 100).await.unwrap().len(),
        4
    );
    // The database refuses a lesson that belongs to nobody.
    assert!(
        st.store
            .add_lessons(p, " ", None, &["Orphan".to_owned()])
            .await
            .is_err()
    );
    assert!(
        sqlx::query("INSERT INTO team_memory(project_id, department, text, created_at) VALUES (?, '', 'x', 0)")
            .bind(p)
            .execute(&st.store.pool)
            .await
            .is_err()
    );
    let _ = std::fs::remove_dir_all(dir);
}

fn report(title: &str, formation: &str, starlings: i64) -> OrderAnswer {
    OrderAnswer {
        formation: formation.into(),
        starlings,
        model: "sonnet".into(),
        delivers: "report".into(),
        done_when: format!("{title} is answered"),
        ..change(title, &format!("Answer {title}"))
    }
}

#[tokio::test]
async fn a_head_answer_in_each_formation_is_stored_with_its_starlings_parts_models_and_bar() {
    let mut worker = Scripted::new(Box::new(writes_tip), Box::new(|_, _| approve()));
    worker.head = Box::new(|_, _| {
        let part = |t: &str, f: &str| fit::PartAnswer {
            title: t.into(),
            what: format!("Write {t}"),
            files: vec![f.into()],
        };
        Ok(answer(
            "One of each",
            vec![
                report("Solo", "solo", 1),
                OrderAnswer {
                    parts: vec![
                        part("Parser", "src/parse.rs"),
                        part("Printer", "src/print.rs"),
                    ],
                    models: vec!["sonnet".into(), "haiku".into()],
                    ..report("Parallel", "parallel", 2)
                },
                report("Chorus", "chorus", 3),
                OrderAnswer {
                    positions: vec!["Use a table".into(), "Use a tree".into()],
                    ..report("Debate", "debate", 2)
                },
                OrderAnswer {
                    legs: vec!["Draft it".into(), "Polish it".into()],
                    ..report("Relay", "relay", 9)
                },
                // Each fallback, stored as solo.
                OrderAnswer {
                    parts: vec![part("Only", "src/only.rs")],
                    ..report("Lone part", "parallel", 2)
                },
                OrderAnswer {
                    positions: vec!["Only one".into()],
                    ..report("Lone side", "debate", 2)
                },
            ],
        ))
    });
    let (st, _repo, _, t, dir) = setup("orders-formations", worker, "normal").await;
    let done = settle(&st, t).await;
    assert_eq!(done.state, "done", "{}", done.outcome);
    let orders = orders_of(&st, t).await;
    assert_eq!(orders.len(), 7);
    let mut views = Vec::new();
    for o in &orders {
        views.push(st.store.work_order(o.id).await.unwrap().unwrap());
    }
    let shape = |w: &super::WorkOrderView| (w.formation.clone(), w.starlings, w.models.clone());
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(shape(&views[0]), ("solo".into(), 1, names(&["sonnet"])));
    assert_eq!(
        shape(&views[1]),
        ("parallel".into(), 2, names(&["sonnet", "haiku"]))
    );
    assert_eq!(
        views[1].parts,
        [
            fit::Part {
                title: "Parser".into(),
                what: "Write Parser".into(),
                files: vec!["src/parse.rs".into()],
            },
            fit::Part {
                title: "Printer".into(),
                what: "Write Printer".into(),
                files: vec!["src/print.rs".into()],
            },
        ]
    );
    assert_eq!(
        shape(&views[2]),
        ("chorus".into(), 3, names(&["sonnet", "opus", "haiku"]))
    );
    assert_eq!(
        shape(&views[3]),
        ("debate".into(), 2, names(&["sonnet", "sonnet"]))
    );
    assert_eq!(views[3].positions, ["Use a table", "Use a tree"]);
    assert_eq!(shape(&views[4]), ("relay".into(), 4, names(&["sonnet"; 4])));
    assert_eq!(views[4].legs, ["Draft it", "Polish it"]);
    assert!(views[4].note.contains("9 starlings do not fit relay: 4"));
    for (w, why) in [
        (&views[5], "parallel needs 2 to 4 parts"),
        (&views[6], "debate needs exactly 2 positions"),
    ] {
        assert_eq!(shape(w), ("solo".into(), 1, names(&["sonnet"])));
        assert!(w.parts.is_empty() && w.positions.is_empty());
        assert!(w.note.contains(why), "{}", w.note);
    }
    for (o, w) in orders.iter().zip(&views) {
        assert_eq!(w.bar, o.done_when, "{}", w.code);
        assert!(w.legs.len() as i64 <= w.starlings);
        // Parallel, relay and chorus ran a starling per seat; a debate's sides argued and the head ruled for side 1;
        // the others ran solo.
        let several = matches!(w.formation.as_str(), "parallel" | "relay" | "chorus");
        let (phase, kept) = match w.formation.as_str() {
            "parallel" | "relay" => ("members", None),
            "chorus" => ("examining", Some(1)),
            "debate" => ("arbitrating", Some(1)),
            _ => ("", None),
        };
        assert_eq!(
            (w.phase.as_str(), w.kept_slot, w.verdict.as_str()),
            (phase, kept, ""),
            "{}",
            w.code
        );
        if w.formation == "debate" {
            assert!(!w.ruling.is_empty() && !w.dissent.is_empty());
        }
        let seats: Vec<Option<i64>> = sqlx::query_scalar(
            "SELECT member FROM runs WHERE task_id = ? AND role = 'starling' ORDER BY member",
        )
        .bind(o.id)
        .fetch_all(&st.store.pool)
        .await
        .unwrap();
        let expected: Vec<Option<i64>> = if several {
            (1..=w.starlings).map(Some).collect()
        } else if w.formation == "debate" {
            Vec::new()
        } else {
            vec![None]
        };
        assert_eq!(seats, expected, "{}", w.code);
        if w.formation == "debate" {
            let turns: Vec<Option<i64>> = sqlx::query_scalar(
                "SELECT member FROM runs WHERE task_id = ? AND role = 'debater' ORDER BY member",
            )
            .bind(o.id)
            .fetch_all(&st.store.pool)
            .await
            .unwrap();
            assert_eq!(turns, [Some(1), Some(1), Some(2), Some(2)]);
        }
    }
    // The plan says how each order is staffed.
    let piece = st.store.task(t).await.unwrap().unwrap();
    assert!(
        piece.plan.contains("parts 2, models sonnet haiku"),
        "{}",
        piece.plan
    );

    // The bar stays what was agreed when the order was written.
    sqlx::query("UPDATE tasks SET done_when = 'Something else' WHERE id = ?")
        .bind(orders[0].id)
        .execute(&st.store.pool)
        .await
        .unwrap();
    assert_eq!(
        st.store
            .work_order(orders[0].id)
            .await
            .unwrap()
            .unwrap()
            .bar,
        "Solo is answered"
    );
    // A list the code cannot read comes back empty; the database refuses what is not a list.
    sqlx::query("UPDATE work_orders SET parts = '[1, 2]', legs = '[{\"x\": 1}]' WHERE task_id = ?")
        .bind(orders[1].id)
        .execute(&st.store.pool)
        .await
        .unwrap();
    let w = st.store.work_order(orders[1].id).await.unwrap().unwrap();
    assert!(w.parts.is_empty() && w.legs.is_empty());
    assert_eq!(w.models, ["sonnet", "haiku"]);
    for bad in ["parts = '{}'", "models = 'not json'", "positions = '\"a\"'"] {
        assert!(
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE work_orders SET {bad} WHERE task_id = {}",
                orders[1].id
            )))
            .execute(&st.store.pool)
            .await
            .is_err(),
            "{bad}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_head_reads_when_to_use_each_formation_that_runs() {
    let sealed = head_message(&super::prompt::HeadInput::default());
    let lines: Vec<&str> = sealed.text().lines().collect();
    for (f, when) in [
        ("solo", "for simple or cheap work"),
        ("parallel", "for big work split into parts"),
        ("chorus", "for critical work"),
        ("debate", "for an open choice between two approaches"),
        ("relay", "for work that builds step by step"),
    ] {
        assert!(fit::RUNNABLE_FORMATIONS.contains(&f));
        let line = lines
            .iter()
            .find(|l| l.starts_with(&format!("- {f}: ")))
            .unwrap_or_else(|| panic!("no line for {f}"));
        assert!(line.contains(when), "{line}");
    }
}

#[test]
fn a_starling_of_a_formation_reads_only_its_own_seat() {
    use super::prompt::{MemberBrief, StarlingInput};
    use crate::formation::MemberKind;
    let order = super::WorkOrderView {
        code: "W-1.1".into(),
        formation: "parallel".into(),
        starlings: 3,
        delivers: "change".into(),
        parts: vec![
            fit::Part {
                title: "PART-ONE".into(),
                what: "SECRET-PART-ONE".into(),
                files: vec!["one.rs".into()],
            },
            fit::Part {
                title: "PART-TWO".into(),
                what: "Write two".into(),
                files: vec!["two.rs".into()],
            },
        ],
        positions: vec!["SECRET-POSITION".into()],
        legs: vec!["SECRET-LEG".into()],
        ..Default::default()
    };
    let input = |kind: MemberKind, brief: &str| StarlingInput {
        order: order.clone(),
        title: "Do it".into(),
        what: "The whole order".into(),
        member: Some(MemberBrief {
            slot: 2,
            of: 3,
            kind,
            title: "PART-TWO".into(),
            brief: brief.into(),
            files: vec!["two.rs".into()],
            handoff: "Leg one did the parser".into(),
            draft: "The draft so far".into(),
        }),
        ..Default::default()
    };
    let read = |i: &StarlingInput| {
        let text = starling_message(i).text().to_owned();
        for secret in [
            "SECRET-PART-ONE",
            "PART-ONE",
            "SECRET-POSITION",
            "SECRET-LEG",
            "one.rs",
        ] {
            assert!(!text.contains(secret), "it reads {secret}");
        }
        let o = open(&text).unwrap();
        for label in o.labels() {
            assert!(STARLING_BLOCKS.contains(&label), "«{label}»");
        }
        (text, o)
    };

    let part = input(MemberKind::Part, "Write two");
    let (text, o) = read(&part);
    assert_eq!(
        o.block("formation"),
        Some("parallel, 3 starlings; you are part 2 of 3")
    );
    assert_eq!(o.block("part"), Some("PART-TWO\n\nWrite two"));
    assert_eq!(o.all("part_file"), ["two.rs"]);
    assert!(text.contains("Do only your `part`"));
    assert!(o.block("handoff").is_none() && o.block("leg").is_none());

    let (_, o) = read(&input(MemberKind::Position, "Use a tree"));
    assert_eq!(o.block("position"), Some("Use a tree"));
    assert!(o.block("part").is_none() && o.block("part_file").is_none());

    let (text, o) = read(&input(MemberKind::Leg, "Polish it"));
    assert_eq!(
        (o.block("leg"), o.block("handoff")),
        (Some("Polish it"), Some("Leg one did the parser"))
    );
    assert!(text.contains("End with your own handoff"));
    assert!(o.block("draft").is_none(), "a change leg has no draft");
    let mut report = input(MemberKind::Leg, "");
    report.order.delivers = "report".into();
    let (_, o) = read(&report);
    assert_eq!(o.block("draft"), Some("The draft so far"));
    assert!(o.block("leg").is_none());

    let (text, o) = read(&input(MemberKind::Candidate, ""));
    assert!(text.contains("Several starlings do this same order on their own"));
    assert_eq!(
        o.block("formation"),
        Some("parallel, 3 starlings; you are candidate 2 of 3")
    );

    // Alone, it reads only the order's formation.
    let alone = StarlingInput {
        member: None,
        ..part
    };
    let (_, o) = read(&alone);
    assert_eq!(o.block("formation"), Some("parallel, 3 starlings"));
    assert!(o.block("part").is_none());
}

#[tokio::test]
async fn a_head_cannot_hand_out_what_the_code_will_not_run() {
    // The shape of what a head is offered: the formations that run, models with tools, never an empty list in the
    // schema.
    let schema = super::prompt::head_schema(&[], &[], &[]);
    let items = &schema["properties"]["orders"]["items"];
    let order = &items["properties"];
    assert!(order["specialty"].get("enum").is_none() && order["model"].get("enum").is_none());
    assert!(order["models"]["items"].get("enum").is_none());
    assert_eq!(order["songs"]["maxItems"], 0);
    assert_eq!(
        order["formation"]["enum"],
        serde_json::json!(fit::RUNNABLE_FORMATIONS)
    );
    assert!(!fit::RUNNABLE_FORMATIONS.is_empty());
    assert_eq!(order["starlings"]["maximum"], fit::MAX_STARLINGS);
    for field in ["parts", "models", "positions", "legs"] {
        assert!(
            items["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r == field),
            "{field}"
        );
    }
    assert_eq!(order["parts"]["maxItems"], fit::MAX_STARLINGS);
    assert_eq!(order["positions"]["maxItems"], 2);
    assert_eq!(
        order["parts"]["items"]["required"],
        serde_json::json!(["title", "what", "files"])
    );
    let models = fit::offered_models("sonnet", &["fable".into()]);
    let refs: Vec<String> = models.iter().map(|m| m.model_ref.clone()).collect();
    let schema = super::prompt::head_schema(
        &["architecture".into()],
        &["engineering.clean_code".into()],
        &refs,
    );
    let order = &schema["properties"]["orders"]["items"]["properties"];
    assert_eq!(
        order["specialty"]["enum"],
        serde_json::json!(["architecture"])
    );
    assert_eq!(
        order["songs"]["items"]["enum"],
        serde_json::json!(["engineering.clean_code"])
    );
    assert!(
        order["model"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m == "ollama:qwen3.8:27b")
    );
    assert!(
        !order["model"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m.as_str().unwrap().starts_with("openai:"))
    );
}

#[tokio::test]
async fn a_report_order_changes_nothing_and_its_question_blocks_it() {
    let mut worker = Scripted::new(Box::new(writes_tip), Box::new(|_, _| approve()));
    worker.head = Box::new(|n, i| {
        let mut h = mirrored(n, i);
        h.answer.orders[0].delivers = "report".into();
        Ok(h)
    });
    worker.report = Box::new(|_, _| {
        Ok(ReportOut {
            summary: "Cannot say".into(),
            needs_user: "Which database?".into(),
            reply: reply(),
            ..Default::default()
        })
    });
    let (st, repo, _, t, dir) = setup("orders-report-asks", worker, "small").await;
    let blocked = settle(&st, t).await;
    assert_eq!(blocked.state, "blocked");
    let did = blocked.blocked_by_decision.expect("it asks the owner");
    assert_eq!(published(&st, did).await.asked_by, "starling");
    assert_eq!(sh(&repo, &["status", "--porcelain"]), "");
    assert_eq!(
        sh(
            &repo,
            &["branch", "--list", "task/*", "--format=%(refname:short)"]
        )
        .lines()
        .count(),
        1
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// A head's review of a starling's delivery, with a text in every field it reads.
fn review_input(delivers: &str) -> super::review::HeadReviewInput {
    use super::review::HeadReviewInput;
    HeadReviewInput {
        piece: crate::work::Task {
            title: "The piece".into(),
            objective: "Its objective".into(),
            done_when: "The piece is done".into(),
            request: "The owner's words".into(),
            ..Default::default()
        },
        you_are: "Ada, head of engineering".into(),
        owner_language: "es".into(),
        board: super::HeadBoard {
            delivery: vec!["A delivery of a piece it waits for".into()],
            open: vec!["Another open piece".into()],
        },
        rules: vec!["An owner rule".into()],
        lessons: vec!["A lesson".into()],
        order: super::WorkOrderView {
            code: "W-7.2".into(),
            head: "Ada".into(),
            specialty: "implementation".into(),
            files: vec!["src/a.rs".into(), "src/b.rs".into()],
            delivers: delivers.into(),
            ..Default::default()
        },
        title: "Build the thing".into(),
        what: "Do the thing".into(),
        done_when: "The thing works".into(),
        orders: vec![
            "W-7.1 Design the thing (done)".into(),
            "W-7.3 Document the thing (todo)".into(),
        ],
        summary: "What the starling did".into(),
        checks: "cargo test passed".into(),
        delivery: "The whole report".into(),
        diff: "diff --git a/src/a.rs b/src/a.rs".into(),
        round: 1,
        rounds: 3,
        retry: Some(crate::detect::Retry {
            open: "The last review was cut short.",
            reason: "It ran out of time".into(),
        }),
        ..Default::default()
    }
}

#[test]
fn a_head_reviews_with_everything_it_knows_of_the_order_and_its_piece() {
    use super::review::{HEAD_REVIEW_BLOCKS, head_review_message};
    let sealed = head_review_message(&review_input("change"));
    let o = open(sealed.text()).expect("sealed");
    for label in o.labels() {
        assert!(HEAD_REVIEW_BLOCKS.contains(&label), "«{label}»");
    }
    assert_eq!(o.block("you_are"), Some("Ada, head of engineering"));
    assert_eq!(o.block("owner_language"), Some("es"));
    assert_eq!(
        o.block("assignment"),
        Some("The piece\n\nIts objective\n\nDone when: The piece is done")
    );
    assert_eq!(o.block("owners_words"), Some("The owner's words"));
    assert_eq!(
        o.all("board_delivery"),
        ["A delivery of a piece it waits for"]
    );
    assert_eq!(o.all("board_open"), ["Another open piece"]);
    assert_eq!(o.all("owner_rule"), ["An owner rule"]);
    assert_eq!(o.all("lesson"), ["A lesson"]);
    assert_eq!(
        o.block("work_order"),
        Some("W-7.2 from Ada to a starling (implementation): Build the thing")
    );
    assert_eq!(o.block("do"), Some("Do the thing"));
    assert_eq!(o.block("done_when"), Some("The thing works"));
    assert_eq!(o.all("file"), ["src/a.rs", "src/b.rs"]);
    assert_eq!(
        o.all("other_order"),
        [
            "W-7.1 Design the thing (done)",
            "W-7.3 Document the thing (todo)"
        ]
    );
    assert_eq!(o.block("starling_summary"), Some("What the starling did"));
    assert_eq!(o.block("checks"), Some("cargo test passed"));
    assert_eq!(o.block("round"), Some("1 of 3"));
    assert_eq!(o.block("retry_reason"), Some("It ran out of time"));
    assert_eq!(
        o.labels().last(),
        Some(&"retry_reason"),
        "the retry reason comes last"
    );
    assert!(sealed.system().contains("You are the head of a department"));
}

#[test]
fn a_review_shows_the_report_of_a_report_order_and_the_change_of_a_change_order() {
    use super::review::head_review_message;
    let report = open(head_review_message(&review_input("report")).text()).unwrap();
    assert_eq!(report.block("delivery"), Some("The whole report"));
    assert!(report.block("change").is_none());

    let change = open(head_review_message(&review_input("change")).text()).unwrap();
    assert_eq!(
        change.block("change"),
        Some("diff --git a/src/a.rs b/src/a.rs")
    );
    assert!(change.block("delivery").is_none());

    let mut quiet = review_input("change");
    quiet.retry = None;
    let o = open(head_review_message(&quiet).text()).unwrap();
    assert!(o.block("retry_reason").is_none());
}

#[test]
fn what_a_review_reads_from_the_board_or_the_starling_stays_inside_its_block() {
    use super::review::head_review_message;
    use crate::envelope::testing::{assert_inert, hostile, same_frame};
    let plain = head_review_message(&review_input("change"));
    let bad = hostile(&plain);
    let joined = bad.join("\n");
    let mut evil = review_input("change");
    evil.board.delivery = bad.clone();
    evil.board.open = bad.clone();
    evil.summary = joined.clone();
    evil.checks = joined.clone();
    evil.diff = joined.clone();
    evil.orders = bad.clone();
    evil.piece.request = joined.clone();
    let sealed = head_review_message(&evil);
    same_frame(&plain, &sealed);
    assert_inert(&sealed, &bad);
    assert_inert(&sealed, &[joined]);

    let mut report = review_input("report");
    report.delivery = bad.join("\n");
    assert_inert(&head_review_message(&report), &bad);
}
