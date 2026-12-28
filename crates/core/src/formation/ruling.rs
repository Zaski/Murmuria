//! The round cap: when an order runs out of rounds, its head rules instead of the order stopping blocked. Accept
//! commits the change as it is and sends the open findings to the backlog; drop cancels the order and discards its
//! change, keeping a copy, and its piece goes back to the head, who plans that work again. In autopilot Murmuria records the ruling as decided on the head's behalf and applies it at
//! once; in manual mode it waits for the owner, with the change parked outside the shared worktree.

use serde_json::json;

use super::OrderCtx;
use super::brakes::{self, RulingFacts};
use super::git;
use super::prompt::{RuleInput, Verdict};
use crate::api::{AppState, Store};
use crate::detect;
use crate::orders::fit::clip;
use crate::pipeline::{
    self, Done, Ending, Launch, MAX_DIFF, Stop, failure, patch, record, setting, settled_for, stage,
};
use crate::work::{Decision, NewBacklog};

/// How a retried ruling opens.
const RETRY_RULING: &str = "Previous attempt gave no usable ruling.";
/// How much of the change in short the head reads.
const CHANGE_CHARS: usize = 4000;

fn serious(f: &pipeline::OpenFinding) -> bool {
    f.severity == "blocking" || f.severity == "major"
}

/// A report order: it delivers a text, and has no change in the worktree.
fn report(cx: &OrderCtx) -> bool {
    cx.order.delivers == "report"
}

/// The head rules on an order at its cap. Its call is retried once without spending the order's rounds; only when
/// it fails twice does the order block. A possible secret left in the change makes the verdict drop.
pub(crate) async fn at_cap<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    why: String,
) -> Result<Done, Stop> {
    let task = &cx.task;
    crate::steps::note(format!(
        "task {}: at the round cap, the head rules: {why}",
        task.id
    ));
    patch(st, task.id, stage("ruling")).await;
    // A restart from here rules again rather than working the order again.
    if let Err(e) = st.store.set_phase(task.id, "ruling").await {
        crate::steps::note(format!("task {}: phase not stored: {e}", task.id));
    }
    let _ = st
        .store
        .add_task_event(task.id, "at_cap", &clip(&why, 600))
        .await;
    let open = st.store.open_findings(task.id).await.unwrap_or_default();
    let secret = open.iter().any(|f| f.source == "lookout")
        || (cx.git && !report(cx) && pipeline::staged_secret(st, cx).await);
    let findings: Vec<String> = open
        .iter()
        .filter(|f| serious(f))
        .map(pipeline::OpenFinding::line)
        .collect();
    let member = super::said(st, cx).await;
    // The change in short: its files and sizes, or what the report delivered.
    let change = if report(cx) {
        member.delivery.clone()
    } else if cx.git {
        pipeline::staged_stat(&cx.cwd, &cx.folder, &cx.task.base_sha)
            .await
            .unwrap_or_default()
    } else {
        String::new()
    };
    let language = st.store.piece_language(cx.piece.id).await.ok().flatten();
    let model = setting(&cx.eff, "head.model")
        .as_str()
        .unwrap_or("opus")
        .to_owned();
    let effort = crate::settings::effort_flag(&setting(&cx.eff, "head.effort"));
    let settled = settled_for(st, task.id).await;
    let mut input = RuleInput {
        task: task.clone(),
        order: cx.order.clone(),
        what: task.objective.clone(),
        bar: cx.bar().to_owned(),
        rules: cx.rules.clone(),
        lessons: cx.lessons.clone(),
        settled: settled.iter().map(brakes::Settled::line).collect(),
        why: why.clone(),
        findings: findings.clone(),
        summary: member.summary.clone(),
        change: clip(&change, CHANGE_CHARS),
        secret,
        manual: cx.manual,
        owner_language: crate::orders::owner_language(language, &cx.eff),
        head: cx.order.head.clone(),
        cwd: cx.cwd.clone(),
        ..Default::default()
    };
    let call = crate::outage::gather::Call {
        project: cx.p.id,
        role: "head",
        model: &model,
        tools: true,
    };
    let seat = crate::outage::gather::seat(st, call)
        .await
        .map_err(Stop::Cap)?;
    let mut tries = 0;
    let out = loop {
        tries += 1;
        let launch = Launch::seated(cx.p.id, task.id, "head", &seat, &effort);
        input.model = launch.model.clone();
        input.effort = launch.effort.clone();
        match st.pipeline.worker.rule(input.clone()).await {
            Ok(o) => {
                record(st, &launch, &o.reply, true, Ending::default()).await;
                break o;
            }
            Err(e) => match failure(st, &launch, None, cx.limit, e).await {
                Ok(note) => input.retry = Some(note),
                Err(Stop::Blocked(reason)) if tries < 2 => {
                    input.retry = Some(detect::Retry {
                        open: RETRY_RULING,
                        reason,
                    });
                }
                Err(Stop::Blocked(reason)) => {
                    return Err(Stop::Blocked(format!(
                        "At the round cap the head could not rule, twice ({reason}). {why}"
                    )));
                }
                Err(stop) => return Err(stop),
            },
        }
    };
    let facts = RulingFacts {
        order_code: cx.order.code.clone(),
        piece_title: cx.piece.title.clone(),
        task_id: task.id,
        head: cx.order.head.clone(),
        secret,
        why: why.clone(),
        findings,
    };
    let ruling = brakes::ruling_decision(&facts, &out, cx.manual);
    let reason = if secret {
        "a possible secret is still in the change".to_owned()
    } else if out.reason.trim().is_empty() {
        out.recommendation.trim().to_owned()
    } else {
        out.reason.trim().to_owned()
    };
    if cx.manual {
        // The change waits outside the shared worktree, so the piece's other orders find it clean.
        if cx.git && !report(cx) {
            park(st, cx).await?;
        }
        let id = st
            .store
            .record_ruling(task, &ruling, &reason, true)
            .await
            .map_err(|e| {
                Stop::Blocked(format!("The head's ruling could not be stored: {e}. {why}"))
            })?;
        let _ = st
            .store
            .add_task_event(
                task.id,
                "ruling",
                &format!("the head recommends {}: {reason}", ruling.verdict.as_str()),
            )
            .await;
        return Err(Stop::Ruled(id));
    }
    let id = st
        .store
        .record_ruling(task, &ruling, &reason, false)
        .await
        .map_err(|e| Stop::Blocked(format!("The head's ruling could not be stored: {e}. {why}")))?;
    crate::steps::note(format!(
        "task {}: the head ruled {} (decision {id}): {reason}",
        task.id,
        ruling.verdict.as_str()
    ));
    let _ = st
        .store
        .add_task_event(
            task.id,
            "ruling",
            &format!("the head ruled {}: {reason}", ruling.verdict.as_str()),
        )
        .await;
    st.emit("decisions", cx.p.id, json!({}));
    apply_verdict(st, cx, ruling.verdict, &reason).await
}

/// Take the order's change out of the worktree and keep it with the order.
async fn park<S: Store>(st: &AppState<S>, cx: &OrderCtx) -> Result<(), Stop> {
    let patch = git::change_patch(&cx.cwd).await.map_err(Stop::Blocked)?;
    let shared = git::shared_patches(&cx.cwd, &cx.folder, &cx.links)
        .await
        .map_err(Stop::Blocked)?;
    st.store
        .park(cx.task.id, &patch, &shared)
        .await
        .map_err(|e| Stop::Blocked(format!("The change could not be kept for the owner: {e}")))?;
    git::discard(&cx.cwd, &cx.folder, &cx.links)
        .await
        .map_err(Stop::Blocked)
}

/// A change parked for the owner goes back into the worktree (the owner chose, or answered in words). One that no
/// longer applies stays parked, and the order blocks with why.
pub(crate) async fn unpark<S: Store>(st: &AppState<S>, cx: &OrderCtx) -> Result<(), Stop> {
    let (patch, shared) = st.store.parked(cx.task.id).await.unwrap_or_default();
    if patch.is_empty() && shared.is_empty() {
        return Ok(());
    }
    let scratch = st
        .pipeline
        .worktrees
        .join(format!("p{}", cx.p.id))
        .join(format!("t{}-parked.patch", cx.task.id));
    if !patch.is_empty() {
        git::apply(&cx.cwd, &patch, &scratch, true)
            .await
            .map_err(|e| {
                Stop::Blocked(format!(
                    "The change kept for the owner's verdict no longer applies: {e}"
                ))
            })?;
    }
    for (rel, change) in &shared {
        let copy = cx.cwd.join(rel);
        let scratch = copy.join(".git").join("murmuria-parked.patch");
        if let Err(why) = git::apply(&copy, change, &scratch, false).await {
            pipeline::leave_shared(st, cx.p.id, &cx.task, rel, change, &why).await;
        }
    }
    let _ = st.store.park(cx.task.id, "", &Default::default()).await;
    crate::steps::note(format!(
        "task {}: the parked change is back in the worktree",
        cx.task.id
    ));
    Ok(())
}

/// Apply the verdict on an order at its cap (the head's, or the owner's in manual mode).
pub(crate) async fn apply_verdict<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    verdict: Verdict,
    note: &str,
) -> Result<Done, Stop> {
    let task = &cx.task;
    if verdict == Verdict::Drop {
        return drop_order(st, cx, note).await;
    }
    if cx.git && !report(cx) {
        unpark(st, cx).await?;
    }
    let member = super::said(st, cx).await;
    let note = if note.trim().is_empty() {
        "the head accepted it".to_owned()
    } else {
        note.trim().to_owned()
    };
    let summary = format!(
        "{}\n\nAccepted at the round cap: {note}",
        member.summary.trim()
    );
    let mut branch = String::new();
    if report(cx) {
        // What the report delivered, as it is.
        if !member.delivery.trim().is_empty() {
            st.store
                .set_delivery(task.id, member.delivery.trim())
                .await
                .map_err(|e| Stop::Blocked(format!("The report could not be stored: {e}")))?;
        }
    } else if cx.git {
        let (diff, _) =
            pipeline::stage_change(&cx.cwd, &cx.folder, &cx.task.base_sha, &cx.links).await?;
        if diff.trim().is_empty() {
            to_backlog(st, cx).await;
            return Ok(Done {
                summary: format!("{summary}\n\n(no changes to commit)"),
                branch,
                cwd: cx.cwd.clone(),
                integrated: None,
            });
        }
        // An accepted change still needs Vigía's pass: what it stops is dropped, never committed.
        patch(st, task.id, stage("vigia")).await;
        let pass = match pipeline::vigia_gate(st, cx).await? {
            Ok(pass) => pass,
            Err(found) => {
                let secret = found.iter().any(|f| f.rule == crate::vigia::Rule::Secret);
                let note = if secret {
                    "a possible secret is still in the change".to_owned()
                } else {
                    clip(
                        &format!("Vigía stops the change: {}", crate::vigia::summary(&found)),
                        600,
                    )
                };
                return drop_order(st, cx, &note).await;
            }
        };
        patch(st, task.id, stage("committing")).await;
        let msg = if member.commit_message.trim().is_empty() {
            format!("Task {}", task.id)
        } else {
            member.commit_message.clone()
        };
        pipeline::commit_change(st, cx, &msg, &pass).await?;
        branch = cx.branch.clone();
    }
    to_backlog(st, cx).await;
    Ok(Done {
        summary,
        branch,
        cwd: cx.cwd.clone(),
        integrated: None,
    })
}

/// The open serious findings of an accepted order become bugs in the backlog, proposed by the head, and every open
/// finding is closed as left for later.
async fn to_backlog<S: Store>(st: &AppState<S>, cx: &OrderCtx) {
    let open = st.store.open_findings(cx.task.id).await.unwrap_or_default();
    let mut added = false;
    for f in open.iter().filter(|f| serious(f)) {
        let mut details = format!("{}: {}", cx.order.code, f.text);
        if !f.proof.is_empty() {
            details.push_str(&format!("\nProof: {}", f.proof));
        }
        let entry = NewBacklog {
            department: cx.task.department.clone(),
            kind: "bug".into(),
            title: clip(&f.text, 120),
            details,
            trigger_note: String::new(),
        };
        added |= st
            .store
            .add_backlog(cx.p.id, entry, "head", "proposed")
            .await
            .is_ok();
    }
    let _ = st.store.close_findings(cx.task.id, "deferred").await;
    if added {
        st.emit("backlog", cx.p.id, json!({}));
        st.emit("projects", cx.p.id, json!({}));
    }
}

/// A change that leaves the worktree for good is kept in the order, cut to [`MAX_DIFF`], so nothing is lost
/// without a trace. Nothing is kept of an empty change.
pub(crate) async fn keep_dropped<S: Store>(st: &AppState<S>, task: i64, change: &str) {
    if change.trim().is_empty() {
        return;
    }
    let cut = (0..=MAX_DIFF.min(change.len()))
        .rev()
        .find(|i| change.is_char_boundary(*i))
        .unwrap_or(0);
    if let Err(e) = st.store.set_dropped_patch(task, &change[..cut]).await {
        crate::steps::note(format!("task {task}: the change was not kept: {e}"));
    }
}

/// A dropped order: its change is kept on the order (never when it holds a possible secret), the worktree goes back
/// to the piece's last commit, and the order ends cancelled with the reason.
async fn drop_order<S: Store>(st: &AppState<S>, cx: &OrderCtx, note: &str) -> Result<Done, Stop> {
    let task = &cx.task;
    let secret = st
        .store
        .open_findings(task.id)
        .await
        .unwrap_or_default()
        .iter()
        .any(|f| f.source == "lookout")
        || (cx.git && !report(cx) && pipeline::staged_secret(st, cx).await);
    let (parked, _) = st.store.parked(task.id).await.unwrap_or_default();
    let worktree = cx.git && !report(cx);
    let change = if !parked.is_empty() {
        parked.clone()
    } else if worktree {
        git::change_patch(&cx.cwd).await.unwrap_or_default()
    } else {
        String::new()
    };
    if !secret {
        keep_dropped(st, task.id, &change).await;
        // What is still in the worktree is kept as a commit too, for the starling that does the work again.
        if worktree && parked.is_empty() && !change.trim().is_empty() {
            let name = crate::orders::dropped_ref(task.id);
            let message = format!("Dropped change of {}", cx.order.code);
            if let Err(e) = git::keep_as_ref(&cx.cwd, &name, &message).await {
                crate::steps::note(format!(
                    "task {}: the change was not kept as a commit: {e}",
                    task.id
                ));
            }
        }
    }
    if worktree && let Err(e) = git::discard(&cx.cwd, &cx.folder, &cx.links).await {
        crate::steps::note(format!(
            "task {}: the dropped change was not discarded: {e}",
            task.id
        ));
    }
    let _ = st.store.park(task.id, "", &Default::default()).await;
    let _ = st.store.close_findings(task.id, "deferred").await;
    let note = if note.trim().is_empty() {
        "dropped at the round cap".to_owned()
    } else {
        note.trim().to_owned()
    };
    Err(Stop::Dropped(note))
}

/// The owner chose on a head's ruling: the order goes back to the queue with that verdict, which its next run
/// applies. False when the decision is not a ruling, or no option with a verdict was chosen.
pub(crate) async fn owner_chose<S: Store>(st: &AppState<S>, d: &Decision) -> bool {
    let Ok(Some(order)) = st.store.ruling_task_of(d.id).await else {
        return false;
    };
    let Some(verdict) = d
        .options
        .iter()
        .find(|o| Some(o.id) == d.chosen)
        .and_then(|o| Verdict::of_effect(&o.effect))
    else {
        return false;
    };
    let note = crate::api::decided_text(d);
    match st.store.apply_owner_ruling(d.id, verdict, &note).await {
        Ok(Some(t)) => {
            crate::steps::note(format!(
                "task {}: the owner ruled {} (decision {})",
                t.id,
                verdict.as_str(),
                d.id
            ));
            st.emit("tasks", t.project_id, json!({"task": t}));
            st.emit("projects", t.project_id, json!({}));
            st.pipeline.kick();
        }
        Ok(None) => crate::steps::note(format!(
            "task {order}: ruling {} recorded, already applied",
            d.id
        )),
        Err(e) => crate::steps::note(format!("task {order}: ruling {} not applied: {e}", d.id)),
    }
    true
}
