//! A parallel order: one starling per part, at the same time, each reading only its own part.
//!
//! A change order's parts each work in a detached worktree of their own, made from the piece's worktree's HEAD
//! ([`super::git`]). A part that is done leaves its change as a binary patch in its seat, and its worktree goes. Then
//! the core merges the parts' patches into the piece's worktree in part order: a conflict goes to the integrator
//! before the next part, and a part that cannot be merged is left out for the head's ruling. One review covers the
//! merged change, and one commit holds it. No part worktree outlives the order's run, whatever ends it: a part cut
//! short keeps what it did as a patch in its seat, and starts from it next time.
//!
//! A report order's parts read the piece's worktree side by side and their deliveries are joined in part order.
//! Outside Git, a change order's parts work one after another in the folder.

use std::path::{Path, PathBuf};

use super::member::{MemberEnd, finish, run_seats, work_seat};
use super::{Member, MemberKind, MemberPatch, MemberState, OrderCtx, Seat, Shape, git};
use crate::api::{AppState, Store};
use crate::integrate::{MAX_RESOLVES, Sides, resolve_once, unmerged};
use crate::orders::fit::clip;
use crate::orders::prompt::{MemberBrief, StarlingInput};
use crate::pipeline::{
    self, Done, Stop, change_loop, halt_off_cap, install_deps, leave_shared, patch, stage,
};

/// The order's parts, in order.
async fn parts<S: Store>(st: &AppState<S>, cx: &OrderCtx) -> Result<Vec<Member>, Stop> {
    let parts: Vec<Member> = st
        .store
        .members(cx.task.id)
        .await
        .map_err(|e| Stop::Blocked(format!("The order's parts could not be read: {e}")))?
        .into_iter()
        .filter(|m| m.kind == MemberKind::Part)
        .collect();
    if parts.is_empty() {
        return Err(Stop::Blocked("The parallel order has no parts".into()));
    }
    Ok(parts)
}

/// What part `m` reads of its seat: its title, what to do and its files.
fn brief(m: &Member, of: i64) -> MemberBrief {
    MemberBrief {
        slot: m.slot,
        of,
        kind: MemberKind::Part,
        title: m.title.clone(),
        brief: m.brief.clone(),
        files: m.files.clone(),
        ..Default::default()
    }
}

/// «part 2 «Parser»», or «candidate 2» in a chorus.
fn name(m: &Member) -> String {
    if m.kind == MemberKind::Candidate {
        format!("candidate {}", m.slot)
    } else if m.title.trim().is_empty() {
        format!("part {}", m.slot)
    } else {
        format!("part {} «{}»", m.slot, m.title.trim())
    }
}

/// The parts still to work: neither done nor merged, nor failed (a failed one went to the head's ruling).
fn to_work(parts: &[Member]) -> Vec<i64> {
    parts
        .iter()
        .filter(|m| matches!(m.state, MemberState::Waiting | MemberState::Working))
        .map(|m| m.slot)
        .collect()
}

/// Why each failed part failed, for the head's ruling.
fn failures(parts: &[Member]) -> Vec<String> {
    parts
        .iter()
        .filter(|m| m.state == MemberState::Failed)
        .map(|m| format!("The {} failed: {}", name(m), m.note.trim()))
        .collect()
}

pub(crate) async fn run<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: StarlingInput,
) -> Result<Done, Stop> {
    if cx.order.delivers == "report" {
        return report(st, cx, base).await;
    }
    if !cx.git {
        return in_turn(st, cx, base).await;
    }
    let start = start_sha(st, cx).await?;
    if matches!(cx.order.phase.as_str(), "" | "members") {
        super::phase(st, cx, "members").await;
        patch(st, cx.task.id, stage("building")).await;
        let all = parts(st, cx).await?;
        let of = all.len() as i64;
        let slots = to_work(&all);
        let worked = {
            let (base, all, start) = (base.clone(), all.clone(), start.clone());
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
                async move { in_worktree(&st, &cx, input, &m, &start, false).await }
            })
            .await
        };
        // Whatever ended the parts, none of their worktrees stays.
        retire(st, cx, &start).await;
        worked?;
        super::phase(st, cx, "merging").await;
    }
    if cx.order.phase != "reviewing" {
        patch(st, cx.task.id, stage("merging")).await;
        let problems = merge(st, cx).await?;
        super::phase(st, cx, "reviewing").await;
        if !problems.is_empty() {
            return Err(Stop::AtCap(problems.join(" ")));
        }
    }
    to_review(st, cx, base).await
}

/// The merged change as one answer to the reviews, on seat 1, unless the order was stopped meanwhile (a small order
/// goes from here straight to its commit).
async fn to_review<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: StarlingInput,
) -> Result<Done, Stop> {
    if let Some(stop) = halt_off_cap(st, cx.p.id, cx.task.id).await {
        return Err(stop);
    }
    let all = parts(st, cx).await?;
    let whole = super::merged_build(Shape::Parallel, &all);
    let mut seat = Seat::of(st, cx, 1).await;
    change_loop(st, cx, &mut seat, base, Some(whole)).await
}

/// The commit the parts start from: the one the order started at, or the worktree's HEAD the first time. A worktree
/// that is not clean then holds what an earlier attempt of this order left (one cut short, or the change parked for
/// a verdict and put back when the order was run again): the parts start over from the commit, so it goes, kept in
/// the order as a patch with an event that says so.
pub(crate) async fn start_sha<S: Store>(st: &AppState<S>, cx: &OrderCtx) -> Result<String, Stop> {
    if !cx.order.start_sha.trim().is_empty() {
        return Ok(cx.order.start_sha.trim().to_owned());
    }
    let (w, task) = (&cx.cwd, cx.task.id);
    let dirty = pipeline::git(w, &["status", "--porcelain"])
        .await
        .map_err(Stop::Blocked)?;
    if !dirty.trim().is_empty() {
        let change = git::change_patch(w).await.map_err(Stop::Blocked)?;
        // A change that may hold a secret is not copied into the database.
        let secret = st
            .store
            .open_findings(task)
            .await
            .unwrap_or_default()
            .iter()
            .any(|f| f.source == "lookout");
        if !secret {
            super::ruling::keep_dropped(st, task, &change).await;
        }
        let note = "the worktree held an earlier attempt's change; the parts start over from the last commit and \
                    the change is kept with the order";
        crate::steps::note(format!("task {task}: {note}"));
        let _ = st.store.add_task_event(task, "leftover_kept", note).await;
        git::discard(w, &cx.folder, &cx.links)
            .await
            .map_err(Stop::Blocked)?;
    }
    let sha = pipeline::git(w, &["rev-parse", "HEAD"])
        .await
        .map_err(Stop::Blocked)?;
    st.store
        .set_start_sha(cx.task.id, &sha)
        .await
        .map_err(|e| Stop::Blocked(format!("The order's start could not be stored: {e}")))?;
    Ok(sha)
}

/// A seat's worktree, made (or found again) from `start`, with what the seat did before put back when its worktree
/// went meanwhile (kept in its seat as a patch). True when it holds earlier work of the seat.
pub(crate) async fn seat_tree<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    m: &Member,
    start: &str,
) -> Result<(PathBuf, bool), Stop> {
    let (p, task) = (cx.p.id, cx.task.id);
    let (wt, reused) = git::member_worktree(
        &cx.folder,
        &st.pipeline.worktrees,
        p,
        task,
        m.slot,
        start,
        &cx.links,
    )
    .await
    .map_err(|e| {
        Stop::Blocked(format!(
            "The worktree of the {} could not be made: {e}",
            name(m)
        ))
    })?;
    if reused || m.patch.trim().is_empty() {
        return Ok((wt, reused));
    }
    match git::apply(&wt, &m.patch, &scratch(st, cx, m.slot), false).await {
        Ok(()) => Ok((wt, true)),
        Err(e) => {
            crate::steps::note(format!(
                "task {task}: what the {} did before could not be put back: {e}",
                name(m)
            ));
            Ok((wt, false))
        }
    }
}

/// One seat in its own worktree ([`seat_tree`]): its dependencies installed, its work, and once done its change kept
/// in its seat as a patch. Its worktree goes then, unless `keep` (a chorus examines it next).
pub(crate) async fn in_worktree<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    mut input: StarlingInput,
    m: &Member,
    start: &str,
    keep: bool,
) -> Result<MemberEnd, Stop> {
    let (p, task) = (cx.p.id, cx.task.id);
    let (wt, earlier) = seat_tree(st, cx, m, start).await?;
    // What a seat cut short did is in its worktree: it is told to review it.
    let resumed = earlier && m.state == MemberState::Working;
    input.deps_note = install_deps(st, p, task, &wt, &cx.links).await;
    input.cwd = wt.clone();
    input.resumed = resumed;
    let end = work_seat(st, cx, input, m.slot).await?;
    if end == MemberEnd::Done {
        let patch = git::member_patch(&wt, start).await.map_err(Stop::Blocked)?;
        let shared = git::shared_patches(&wt, &cx.folder, &cx.links)
            .await
            .map_err(Stop::Blocked)?;
        let kept = MemberPatch {
            patch: Some(patch),
            shared: Some(shared),
            ..Default::default()
        };
        finish(st, task, m.slot, kept).await;
        if !keep {
            for w in git::remove_member(&cx.folder, &st.pipeline.worktrees, p, task, m.slot).await {
                crate::steps::note(format!("task {task}: {w}"));
            }
        }
    }
    Ok(end)
}

/// A file outside every worktree for a seat's patch.
pub(crate) fn scratch<S: Store>(st: &AppState<S>, cx: &OrderCtx, slot: i64) -> PathBuf {
    st.pipeline
        .worktrees
        .join(format!("p{}", cx.p.id))
        .join(format!("t{}-m{slot}.patch", cx.task.id))
}

/// Every seat's worktree goes. A seat not done keeps what it did as a patch in its seat first, so it starts from it
/// next time, and nothing is lost if it never runs again.
pub(crate) async fn retire<S: Store>(st: &AppState<S>, cx: &OrderCtx, start: &str) {
    let (p, task) = (cx.p.id, cx.task.id);
    let root = &st.pipeline.worktrees;
    for m in st.store.members(task).await.unwrap_or_default() {
        let dir = git::member_dir(root, p, task, m.slot);
        if std::fs::symlink_metadata(&dir).is_err() {
            continue;
        }
        if !matches!(m.state, MemberState::Done | MemberState::Merged)
            && dir.join(".git").exists()
            && let Ok(change) = git::member_patch(&dir, start).await
            && !change.trim().is_empty()
        {
            let kept = MemberPatch {
                patch: Some(change),
                ..Default::default()
            };
            let _ = st.store.patch_member(task, m.slot, kept).await;
        }
        for w in git::remove_member(&cx.folder, root, p, task, m.slot).await {
            crate::steps::note(format!("task {task}: {w}"));
        }
    }
}

/// Merge every done part into the piece's worktree, in part order, from a clean worktree (a restart merges them all
/// again). Returns what kept parts out: failed ones and ones whose conflicts the integrator could not resolve.
async fn merge<S: Store>(st: &AppState<S>, cx: &OrderCtx) -> Result<Vec<String>, Stop> {
    let w = &cx.cwd;
    git::discard(w, &cx.folder, &cx.links)
        .await
        .map_err(Stop::Blocked)?;
    let all = parts(st, cx).await?;
    let mut problems = failures(&all);
    let mut merged: Vec<String> = Vec::new();
    for m in all
        .iter()
        .filter(|m| matches!(m.state, MemberState::Done | MemberState::Merged))
    {
        // An order cancelled or paused while parts merge stops before the next one.
        if let Some(stop) = halt_off_cap(st, cx.p.id, cx.task.id).await {
            return Err(stop);
        }
        let outcome = if m.patch.trim().is_empty() {
            Ok(())
        } else {
            merge_one(st, cx, m, &merged).await?
        };
        match outcome {
            Ok(()) => {
                apply_shared(st, cx, m).await;
                let done = MemberPatch {
                    state: Some(MemberState::Merged),
                    ..Default::default()
                };
                let _ = st.store.patch_member(cx.task.id, m.slot, done).await;
                merged.push(format!("{}: {}", name(m), clip(&m.summary, 300)));
            }
            Err(why) => {
                let note = format!("The {} could not be merged: {why}", name(m));
                crate::steps::note(format!("task {}: {note}", cx.task.id));
                let _ = st
                    .store
                    .add_task_event(cx.task.id, "part_left_out", &clip(&note, 600))
                    .await;
                let left = MemberPatch {
                    state: Some(MemberState::Failed),
                    note: Some(clip(&why, 600)),
                    ..Default::default()
                };
                let _ = st.store.patch_member(cx.task.id, m.slot, left).await;
                problems.push(note);
            }
        }
    }
    Ok(problems)
}

/// What a seat changed in the linked repositories goes into their copies in the piece's worktree; a change that does
/// not apply is left for the owner as a page in Documentation.
pub(crate) async fn apply_shared<S: Store>(st: &AppState<S>, cx: &OrderCtx, m: &Member) {
    for (rel, change) in &m.shared {
        let copy = cx.cwd.join(rel);
        let scratch = copy.join(".git").join("murmuria-part.patch");
        if let Err(why) = git::apply(&copy, change, &scratch, false).await {
            leave_shared(st, cx.p.id, &cx.task, rel, change, &why).await;
        }
    }
}

/// Merge one part's patch with a three-way apply. Conflicts go to the integrator, at most [`MAX_RESOLVES`] times;
/// unresolved, the worktree goes back to how it was before this part, and why comes back.
async fn merge_one<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    m: &Member,
    merged: &[String],
) -> Result<Result<(), String>, Stop> {
    let w: &Path = &cx.cwd;
    let before = git::snapshot(w).await.map_err(Stop::Blocked)?;
    let first = match git::merge_patch(w, &m.patch, &scratch(st, cx, m.slot)).await {
        Ok(()) => return Ok(Ok(())),
        Err(e) => e,
    };
    let files = unmerged(w).await;
    if files.is_empty() {
        let _ = git::restore(w, &before, &cx.links).await;
        return Ok(Err(first));
    }
    let cfg = crate::integrate::Config::of(&cx.eff);
    let mut retry = None;
    let mut last = first;
    for attempt in 1..=MAX_RESOLVES {
        let _ = st
            .store
            .add_task_event(
                cx.task.id,
                "conflict",
                &format!(
                    "merging the {}: conflict in {}; the integrator resolves it ({attempt} of {MAX_RESOLVES})",
                    name(m),
                    files.join(", ")
                ),
            )
            .await;
        let sides = Sides {
            during: format!("merging {} into the work order", name(m)),
            theirs: merged.join("\n"),
            ours: format!("{}: {}", name(m), clip(&m.summary, 600)),
            ..Default::default()
        };
        let p = &cx.p;
        let (model, effort) = (&cfg.model, &cfg.effort);
        match resolve_once(st, p, &cx.task, w, model, effort, &files, sides, &mut retry).await? {
            None => {
                // All it touched, not only the conflicted files.
                pipeline::git(w, &["add", "-A"])
                    .await
                    .map_err(Stop::Blocked)?;
                return Ok(Ok(()));
            }
            Some(why) => last = why,
        }
    }
    if let Err(e) = git::restore(w, &before, &cx.links).await {
        return Err(Stop::Blocked(format!(
            "The worktree could not be put back after the {} could not be merged: {e}",
            name(m)
        )));
    }
    Ok(Err(format!(
        "the conflicts in {} were not resolved after {MAX_RESOLVES} attempts: {last}",
        files.join(", ")
    )))
}

/// A parallel report: every part reads the piece's worktree at the same time (they change nothing), and the
/// deliveries are joined in part order.
async fn report<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: StarlingInput,
) -> Result<Done, Stop> {
    super::phase(st, cx, "members").await;
    patch(st, cx.task.id, stage("reporting")).await;
    let all = parts(st, cx).await?;
    let of = all.len() as i64;
    {
        let all = all.clone();
        run_seats(st, cx, to_work(&all), move |st, cx, slot| {
            let m = all
                .iter()
                .find(|m| m.slot == slot)
                .cloned()
                .unwrap_or_default();
            let input = StarlingInput {
                member: Some(brief(&m, of)),
                resumed: m.state == MemberState::Working,
                cwd: cx.cwd.clone(),
                ..base.clone()
            };
            async move {
                let end = work_seat(&st, &cx, input, slot).await?;
                if end == MemberEnd::Done {
                    finish(&st, cx.task.id, slot, Default::default()).await;
                }
                Ok(end)
            }
        })
        .await?;
    }
    let all = parts(st, cx).await?;
    let problems = failures(&all);
    if !problems.is_empty() {
        return Err(Stop::AtCap(problems.join(" ")));
    }
    let whole = super::merged_build(Shape::Parallel, &all);
    super::deliver(st, cx, &super::joined_deliveries(&all), whole.summary).await
}

/// A change order outside Git: there is one folder, so its parts work in it one after another, and the change is
/// reviewed as one.
async fn in_turn<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: StarlingInput,
) -> Result<Done, Stop> {
    if cx.order.phase != "reviewing" {
        super::phase(st, cx, "members").await;
        patch(st, cx.task.id, stage("building")).await;
        let all = parts(st, cx).await?;
        let of = all.len() as i64;
        for m in all.iter().filter(|m| to_work(&all).contains(&m.slot)) {
            let input = StarlingInput {
                member: Some(brief(m, of)),
                resumed: m.state == MemberState::Working,
                cwd: cx.cwd.clone(),
                ..base.clone()
            };
            if work_seat(st, cx, input, m.slot).await? == MemberEnd::Done {
                finish(st, cx.task.id, m.slot, Default::default()).await;
            }
        }
        super::phase(st, cx, "reviewing").await;
        let problems = failures(&parts(st, cx).await?);
        if !problems.is_empty() {
            return Err(Stop::AtCap(problems.join(" ")));
        }
    }
    to_review(st, cx, base).await
}
