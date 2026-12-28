//! A chorus: 2 to 4 starlings do the same order on their own, each on its own model, and the best attempt is kept.
//!
//! A change order's candidates each work in a detached worktree of their own, made from the piece's worktree's HEAD
//! ([`super::parallel::in_worktree`]); a report order's read the piece's worktree side by side. Then every member
//! examines every other one's attempt (`Worker::examine`), each pair once: its faults go through the brakes, so only a
//! proven serious fault counts against an attempt. The attempt with the fewest of them is kept (a tie goes to the
//! cheaper, then the lower seat); the others are discarded with their change kept in their seats. The kept change is
//! applied to the piece's worktree and goes through the lookout, the reviews and one commit; a kept report is the
//! order's delivery. A restart goes on from where the order stood: attempts not done, pairs not examined, or the merge
//! of the kept one.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use super::brakes::{self, Candidate, Settled};
use super::member::{MemberEnd, finish, run_seats, work_seat};
use super::parallel::{apply_shared, in_worktree, retire, scratch, seat_tree, start_sha};
use super::prompt::ExamineInput;
use super::store::KeepAttempt;
use super::{Member, MemberKind, MemberPatch, MemberState, OrderCtx, Seat, git};
use crate::api::{AppState, Store};
use crate::detect;
use crate::orders::fit::clip;
use crate::orders::prompt::{MemberBrief, StarlingInput};
use crate::pipeline::{
    Answer, BuildOut, Done, Launch, MAX_DIFF, StarlingGate, Stop, change_loop, failure,
    halt_off_cap, halt_on, judge, patch, settled_for, stage,
};

/// How a retried examination opens.
const RETRY_EXAM: &str = "Previous attempt failed";

fn report(cx: &OrderCtx) -> bool {
    cx.order.delivers == "report"
}

fn serious(severity: &str) -> bool {
    matches!(severity, "blocking" | "major")
}

/// The order's candidates, in seat order.
async fn candidates<S: Store>(st: &AppState<S>, cx: &OrderCtx) -> Result<Vec<Member>, Stop> {
    let all: Vec<Member> = st
        .store
        .members(cx.task.id)
        .await
        .map_err(|e| Stop::Blocked(format!("The chorus's candidates could not be read: {e}")))?
        .into_iter()
        .filter(|m| m.kind == MemberKind::Candidate)
        .collect();
    if all.len() < 2 {
        return Err(Stop::Blocked(
            "The chorus has fewer than two candidates".into(),
        ));
    }
    Ok(all)
}

pub(crate) async fn run<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: StarlingInput,
) -> Result<Done, Stop> {
    let task = cx.task.id;
    if !report(cx) && !cx.git {
        // One folder: attempts at the same change cannot be kept apart, so one starling does it.
        let note = "a chorus needs Git to keep its attempts apart: solo";
        let _ = st.store.note_order(task, note).await;
        crate::steps::note(format!("task {task}: {note}"));
        return super::solo(st, cx, base, 1).await;
    }
    let start = if report(cx) {
        String::new()
    } else {
        start_sha(st, cx).await?
    };
    // An attempt already kept means the pick was made: a restart goes on from there, whatever phase it stopped in.
    let mut phase = cx.order.phase.as_str();
    if kept_attempt(st, cx).await?.is_some() && matches!(phase, "" | "members" | "examining") {
        phase = "merging";
    }
    if matches!(phase, "" | "members") {
        super::phase(st, cx, "members").await;
        let working = if report(cx) { "reporting" } else { "building" };
        patch(st, task, stage(working)).await;
        attempts(st, cx, &base, &start).await?;
        super::phase(st, cx, "examining").await;
    }
    if matches!(phase, "" | "members" | "examining") {
        patch(st, task, stage("examining")).await;
        let examined = examine_all(st, cx, &base.effort, &start).await;
        if examined.is_err() && !report(cx) {
            retire(st, cx, &start).await;
        }
        examined?;
        keep_best(st, cx, &start).await?;
    }
    let kept = kept_attempt(st, cx)
        .await?
        .ok_or_else(|| Stop::Blocked("The chorus kept no attempt".into()))?;
    if report(cx) {
        return super::deliver(st, cx, &kept.delivery, kept.summary.clone()).await;
    }
    if phase != "reviewing" {
        patch(st, task, stage("merging")).await;
        merge_kept(st, cx, &kept).await?;
        super::phase(st, cx, "reviewing").await;
    }
    // A small order goes from here straight to its commit: one stopped meanwhile stops here.
    if let Some(stop) = halt_off_cap(st, cx.p.id, task).await {
        return Err(stop);
    }
    let whole = BuildOut {
        summary: kept.summary.clone(),
        checks: kept.checks.clone(),
        commit_message: kept.commit_message.clone(),
        ..Default::default()
    };
    // The kept attempt's own starling fixes what the reviews find.
    let mut seat = Seat::of(st, cx, kept.slot).await;
    change_loop(st, cx, &mut seat, base, Some(whole)).await
}

/// What candidate `m` reads of its seat: only that several starlings do the same order.
fn brief(m: &Member, of: i64) -> MemberBrief {
    MemberBrief {
        slot: m.slot,
        of,
        kind: MemberKind::Candidate,
        ..Default::default()
    }
}

/// Every candidate not done yet does the whole order: a change in its own worktree (kept for the examinations), a
/// report in the piece's. A stop leaves no worktree behind: what a candidate did is kept in its seat.
async fn attempts<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: &StarlingInput,
    start: &str,
) -> Result<(), Stop> {
    let all = candidates(st, cx).await?;
    let of = all.len() as i64;
    let slots: Vec<i64> = all
        .iter()
        .filter(|m| matches!(m.state, MemberState::Waiting | MemberState::Working))
        .map(|m| m.slot)
        .collect();
    let worked = {
        let (base, start, report) = (base.clone(), start.to_owned(), report(cx));
        run_seats(st, cx, slots, move |st, cx, slot| {
            let m = all
                .iter()
                .find(|m| m.slot == slot)
                .cloned()
                .unwrap_or_default();
            let input = StarlingInput {
                member: Some(brief(&m, of)),
                ..base.clone()
            };
            let start = start.clone();
            async move {
                if !report {
                    return in_worktree(&st, &cx, input, &m, &start, true).await;
                }
                let input = StarlingInput {
                    resumed: m.state == MemberState::Working,
                    cwd: cx.cwd.clone(),
                    ..input
                };
                let end = work_seat(&st, &cx, input, slot).await?;
                if end == MemberEnd::Done {
                    finish(&st, cx.task.id, slot, Default::default()).await;
                }
                Ok(end)
            }
        })
        .await
    };
    if worked.is_err() && !report(cx) {
        retire(st, cx, start).await;
    }
    worked.map(|_| ())
}

/// Every member examines every other member's finished attempt, each pair once (a failed member still examines):
/// at most two examiners at a time, each going through its pairs in seat order.
async fn examine_all<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    effort: &str,
    start: &str,
) -> Result<(), Stop> {
    let task = cx.task.id;
    let all = candidates(st, cx).await?;
    let done =
        st.store.exams_done(task).await.map_err(|e| {
            Stop::Blocked(format!("The chorus's examinations could not be read: {e}"))
        })?;
    let attempts: Vec<&Member> = all
        .iter()
        .filter(|m| m.state == MemberState::Done)
        .collect();
    let mut plan: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for e in &all {
        for c in &attempts {
            if c.slot != e.slot && !done.contains(&(c.slot, e.slot)) {
                plan.entry(e.slot).or_default().push(c.slot);
            }
        }
    }
    if plan.is_empty() {
        return Ok(());
    }
    // Each attempt is examined where it was made; a worktree that went meanwhile is made again from its patch.
    let mut trees: HashMap<i64, PathBuf> = HashMap::new();
    for c in &attempts {
        let at = if report(cx) {
            cx.cwd.clone()
        } else {
            seat_tree(st, cx, c, start).await?.0
        };
        trees.insert(c.slot, at);
    }
    let settled = settled_for(st, task).await;
    let examiners: Vec<i64> = plan.keys().copied().collect();
    let of = all.len() as i64;
    let effort = effort.to_owned();
    run_seats(st, cx, examiners, move |st, cx, e| {
        let pairs: Vec<(Member, PathBuf)> = plan
            .get(&e)
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let m = all.iter().find(|m| m.slot == *c)?.clone();
                Some((m, trees.get(c)?.clone()))
            })
            .collect();
        let examiner = all
            .iter()
            .find(|m| m.slot == e)
            .cloned()
            .unwrap_or_default();
        let (settled, effort) = (settled.clone(), effort.clone());
        async move {
            for (candidate, at) in &pairs {
                let pair = Pair {
                    examiner: &examiner,
                    candidate,
                    of,
                    at,
                    settled: &settled,
                    effort: &effort,
                };
                examine(&st, &cx, pair).await?;
            }
            Ok(MemberEnd::Done)
        }
    })
    .await
    .map(|_| ())
}

/// One examination: who examines which attempt, where, and against what.
struct Pair<'a> {
    examiner: &'a Member,
    candidate: &'a Member,
    of: i64,
    /// Where the attempt is: its worktree (a change) or the piece's (a report).
    at: &'a PathBuf,
    settled: &'a [Settled],
    effort: &'a str,
}

/// One member examines one attempt, on the examiner's model and under its seat's process key, judged like any run.
/// A call that fails or is flagged is made once more; twice, the pair counts as examined with no faults. The faults
/// go through the brakes against the attempt's own files and change, and are stored with the pair.
async fn examine<S: Store>(st: &AppState<S>, cx: &OrderCtx, pair: Pair<'_>) -> Result<(), Stop> {
    let (task, e, c) = (cx.task.id, pair.examiner.slot, pair.candidate);
    let report = report(cx);
    let patch_text = clip(&c.patch, MAX_DIFF);
    let mut input = ExamineInput {
        task: cx.task.clone(),
        order: cx.order.clone(),
        bar: cx.bar().to_owned(),
        rules: cx.rules.clone(),
        settled: pair.settled.iter().map(Settled::line).collect(),
        examiner: e,
        candidate: c.slot,
        of: pair.of,
        summary: c.summary.clone(),
        checks: c.checks.clone(),
        diff: patch_text.clone(),
        delivery: c.delivery.clone(),
        cwd: pair.at.clone(),
        ..Default::default()
    };
    let mut why = String::new();
    let mut model = Seat::new(e, &pair.examiner.model, &cx.order.model).model;
    // The restricted model the examination was just moved off after a refusal; the next run records it.
    let mut off = String::new();
    let mut attempt = 1;
    // An examiner is a starling of the order: out of usage, it goes where `usage.when_out` lets a starling go.
    let mut gate = StarlingGate::new(pair.effort);
    loop {
        let mut set = Launch::member(cx.p.id, task, e, "examiner", &model, pair.effort);
        set.rerouted_from = std::mem::take(&mut off);
        let launch = gate.launch(st, &set).await?;
        input.model = launch.model.clone();
        input.effort = launch.effort.clone();
        input.key = launch.key;
        match st.pipeline.worker.examine(input.clone()).await {
            Ok(out) => {
                let gist = std::iter::once(format!("candidate {}", c.slot))
                    .chain(
                        out.faults
                            .iter()
                            .map(|f| format!("[{}] {}", f.severity, f.text)),
                    )
                    .chain(std::iter::once(out.summary.clone()))
                    .collect::<Vec<_>>()
                    .join("\n");
                let answer = Answer {
                    summary: &out.summary,
                    gist,
                    diff: None,
                    untouched: false,
                    asked: false,
                };
                let found = judge(st, &launch, &out.reply, answer).await;
                if found.outcome == detect::Outcome::Ok {
                    let at = pair.at.clone();
                    let read = move |path: &str| std::fs::read_to_string(at.join(path)).ok();
                    let sifted = brakes::sift(
                        &out.faults,
                        &brakes::SiftContext {
                            settled: pair.settled,
                            sources: brakes::ProofSources {
                                read: &read,
                                diff: &c.patch,
                                delivery: &c.delivery,
                                commands: !report,
                            },
                            source: "examiner",
                        },
                    );
                    // Stored before a stop is heeded: an answer that came back is never asked for again.
                    store_faults(st, task, c.slot, e, &sifted.kept).await?;
                    return match halt_on(st, cx.p.id, task, &launch.model).await {
                        Some(stop) => Err(stop),
                        None => Ok(()),
                    };
                }
                if let Some(stop) = halt_on(st, cx.p.id, task, &launch.model).await {
                    return Err(stop);
                }
                // Refused on an order whose refused work moved: examined there, and no attempt is spent.
                if let Some(to) = super::review_rerouted(st, cx, &model, &found).await {
                    off = std::mem::replace(&mut model, to);
                    input.retry = None;
                    continue;
                }
                why = found.reason.clone();
                input.retry = Some(detect::retry_note(&found));
            }
            Err(err) => match failure(st, &launch, None, cx.limit, err).await {
                Ok(note) => input.retry = Some(note),
                Err(Stop::Blocked(reason)) => {
                    why = reason.clone();
                    input.retry = Some(detect::Retry {
                        open: RETRY_EXAM,
                        reason,
                    });
                }
                // Cut by the limit and moved: examined elsewhere, and no attempt is spent.
                Err(stop) => {
                    gate.after(st, &set, &launch, stop).await?;
                    continue;
                }
            },
        }
        if attempt == 2 {
            break;
        }
        attempt += 1;
    }
    crate::steps::note(format!(
        "task {task}: seat {e} could not examine candidate {} ({why}): no faults counted",
        c.slot
    ));
    store_faults(st, task, c.slot, e, &[]).await
}

async fn store_faults<S: Store>(
    st: &AppState<S>,
    task: i64,
    candidate: i64,
    examiner: i64,
    faults: &[brakes::NewFinding],
) -> Result<(), Stop> {
    st.store
        .add_faults(task, candidate, examiner, faults)
        .await
        .map_err(|e| Stop::Blocked(format!("An examination could not be stored: {e}")))
}

/// The proven serious faults the others found in one attempt.
async fn proven_faults<S: Store>(st: &AppState<S>, task: i64, slot: i64) -> Vec<String> {
    st.store
        .faults_of(task, slot)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|(severity, _, proven)| *proven && serious(severity))
        .map(|(_, text, _)| text)
        .collect()
}

/// The attempt with the fewest proven serious faults is kept ([`brakes::pick`]); the other finished ones are
/// discarded, their change kept in their seats and their worktrees gone. Every candidate failed: the round cap.
async fn keep_best<S: Store>(st: &AppState<S>, cx: &OrderCtx, start: &str) -> Result<(), Stop> {
    let task = cx.task.id;
    let all = candidates(st, cx).await?;
    let mut pool = Vec::new();
    for m in &all {
        let faults = proven_faults(st, task, m.slot).await;
        let counted = MemberPatch {
            faults: Some(brakes::unique_points(&faults) as i64),
            ..Default::default()
        };
        let _ = st.store.patch_member(task, m.slot, counted).await;
        pool.push(Candidate {
            slot: m.slot,
            failed: m.state != MemberState::Done,
            faults,
            cost: st.store.member_cost(task, m.slot).await.unwrap_or(0.0),
        });
    }
    let Some(best) = brakes::pick(&pool) else {
        if !report(cx) {
            retire(st, cx, start).await;
        }
        let why: Vec<String> = all
            .iter()
            .map(|m| format!("candidate {}: {}", m.slot, m.note.trim()))
            .collect();
        return Err(Stop::AtCap(format!(
            "Every candidate of the chorus failed. {}",
            why.join("; ")
        )));
    };
    let mut said = Vec::new();
    let mut seats = Vec::new();
    for (m, c) in all.iter().zip(&pool) {
        let points = brakes::unique_points(&c.faults);
        let mut seat = MemberPatch {
            faults: Some(points as i64),
            ..Default::default()
        };
        if m.slot == best {
            said.push(format!(
                "candidate {} kept ({points} proven serious faults)",
                m.slot
            ));
            seat.state = Some(MemberState::Kept);
        } else {
            let mut line = format!("candidate {}: {points} proven serious faults", m.slot);
            if !c.faults.is_empty() {
                line.push_str(&format!(" ({})", c.faults.join("; ")));
            }
            said.push(line.clone());
            if m.state == MemberState::Done {
                seat.state = Some(MemberState::Discarded);
                seat.note = Some(clip(&line, 600));
            } else if !report(cx) {
                // A failed attempt's change is kept in its seat before its worktree goes.
                seat.patch = left_change(st, cx, m.slot, start).await;
            }
        }
        seats.push((m.slot, seat));
    }
    // The pick, every seat's state and the next phase in one write, before any worktree goes: a restart past it
    // goes on to the merge of the kept attempt and never picks again.
    let keep = KeepAttempt {
        slot: best,
        seats,
        phase: (!report(cx)).then_some("merging"),
    };
    st.store
        .keep_attempt(task, keep)
        .await
        .map_err(|e| Stop::Blocked(format!("The kept attempt could not be stored: {e}")))?;
    if !report(cx) {
        drop_trees(st, cx, &all, Some(best)).await;
    }
    let note = said.join("; ");
    crate::steps::note(format!("task {task}: {note}"));
    let _ = st
        .store
        .add_task_event(task, "chorus_kept", &clip(&note, 1200))
        .await;
    st.emit("tasks", cx.p.id, serde_json::json!({}));
    Ok(())
}

/// What a seat's worktree holds against the order's start, if anything.
async fn left_change<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    slot: i64,
    start: &str,
) -> Option<String> {
    let dir = git::member_dir(&st.pipeline.worktrees, cx.p.id, cx.task.id, slot);
    if !dir.join(".git").exists() {
        return None;
    }
    git::member_patch(&dir, start)
        .await
        .ok()
        .filter(|change| !change.trim().is_empty())
}

/// The worktrees of the attempts, but `keep`'s, go; removing one already gone changes nothing.
async fn drop_trees<S: Store>(st: &AppState<S>, cx: &OrderCtx, all: &[Member], keep: Option<i64>) {
    let task = cx.task.id;
    for m in all.iter().filter(|m| Some(m.slot) != keep) {
        for w in git::remove_member(&cx.folder, &st.pipeline.worktrees, cx.p.id, task, m.slot).await
        {
            crate::steps::note(format!("task {task}: {w}"));
        }
    }
}

/// The kept attempt, if the chorus kept one already.
async fn kept_attempt<S: Store>(st: &AppState<S>, cx: &OrderCtx) -> Result<Option<Member>, Stop> {
    Ok(candidates(st, cx)
        .await?
        .into_iter()
        .find(|m| m.state == MemberState::Kept))
}

/// The kept change goes into the piece's worktree, clean at the order's start (a restart applies it again), with its
/// linked repositories' changes; then its own worktree goes.
async fn merge_kept<S: Store>(st: &AppState<S>, cx: &OrderCtx, kept: &Member) -> Result<(), Stop> {
    git::discard(&cx.cwd, &cx.folder, &cx.links)
        .await
        .map_err(Stop::Blocked)?;
    if !kept.patch.trim().is_empty() {
        git::apply(&cx.cwd, &kept.patch, &scratch(st, cx, kept.slot), true)
            .await
            .map_err(|e| {
                Stop::Blocked(format!(
                    "The kept attempt of candidate {} does not apply to the order's worktree: {e}",
                    kept.slot
                ))
            })?;
    }
    apply_shared(st, cx, kept).await;
    // Every attempt's worktree goes, the others' too in case a restart came before they went.
    drop_trees(st, cx, &candidates(st, cx).await?, None).await;
    Ok(())
}
