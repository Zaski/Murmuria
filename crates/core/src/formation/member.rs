//! One starling of a formation at work: a run of its own (`runs.member`), on its seat's model, under its own process
//! key, with its own rounds of retries; and several of them at once, inside the scheduler's limit on processes.

use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;

use super::{MemberPatch, MemberState, OrderCtx, Seat};
use crate::api::{AppState, Store};
use crate::claude::{self, CallError, Reply};
use crate::detect;
use crate::orders::prompt::StarlingInput;
use crate::pipeline::{
    Answer, Launch, Question, StarlingGate, Stop, WorkFuture, failure, halt_on, judge,
    judged_change, propose, reroute, worktree_state,
};
use crate::work::NewDecision;

/// What a seat's work came to: done, or out of its rounds (why). A stop of the whole order is a [`Stop`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MemberEnd {
    Done,
    Failed(String),
}

/// A seat's answer, whether it built, reported or argued a debate turn.
#[derive(Debug, Default)]
pub(crate) struct Said {
    pub(crate) summary: String,
    pub(crate) checks: String,
    pub(crate) commit_message: String,
    /// A report, or a debate turn's argument.
    pub(crate) delivery: String,
    pub(crate) handoff: String,
    pub(crate) needs_user: String,
    pub(crate) question: Option<NewDecision>,
    pub(crate) backlog: Vec<(String, String, String)>,
    /// What is compared with the seat's previous answer to tell a repeat.
    pub(crate) gist: String,
    pub(crate) reply: Reply,
}

/// What the seat said, for its row: a report's delivery is its summary when it gave no delivery.
fn kept(said: &Said) -> MemberPatch {
    let delivery = if said.delivery.trim().is_empty() {
        said.summary.trim()
    } else {
        said.delivery.trim()
    };
    MemberPatch {
        summary: Some(said.summary.trim().to_owned()),
        checks: Some(said.checks.trim().to_owned()),
        commit_message: Some(said.commit_message.trim().to_owned()),
        delivery: Some(delivery.to_owned()),
        handoff: Some(said.handoff.trim().to_owned()),
        ..Default::default()
    }
}

pub(crate) async fn set<S: Store>(st: &AppState<S>, task: i64, slot: i64, p: MemberPatch) {
    if let Err(e) = st.store.patch_member(task, slot, p).await {
        crate::steps::note(format!("task {task}: seat {slot} not stored: {e}"));
    }
}

/// A seat is done: its state, and what else the caller keeps with it (a part's patch).
pub(crate) async fn finish<S: Store>(st: &AppState<S>, task: i64, slot: i64, more: MemberPatch) {
    let p = MemberPatch {
        state: Some(MemberState::Done),
        ..more
    };
    set(st, task, slot, p).await;
}

/// The seat ran out of its rounds: it is marked failed with why, and the order goes on to its head's ruling.
pub(crate) async fn failed<S: Store>(
    st: &AppState<S>,
    task: i64,
    slot: i64,
    why: String,
) -> Result<MemberEnd, Stop> {
    crate::steps::note(format!("task {task}: seat {slot} failed: {why}"));
    let p = MemberPatch {
        state: Some(MemberState::Failed),
        note: Some(why.clone()),
        ..Default::default()
    };
    set(st, task, slot, p).await;
    Ok(MemberEnd::Failed(why))
}

/// One round of the seat's own spent on a call that broke: the note to call again with, or why it is out of rounds.
async fn spend<S: Store>(
    st: &AppState<S>,
    task: i64,
    slot: i64,
    round: &mut i64,
    limit: i64,
    why: &str,
) -> Result<detect::Retry, String> {
    *round += 1;
    if *round >= limit {
        return Err(format!(
            "Starling call failed {} ({limit} used): {why}",
            detect::BLOCK_NO_ROUNDS
        ));
    }
    crate::steps::note(format!(
        "task {task}: seat {slot} called again after its call failed ({} of {limit} rounds spent)",
        *round
    ));
    let spent = MemberPatch {
        rounds: Some(*round),
        ..Default::default()
    };
    set(st, task, slot, spent).await;
    Ok(detect::Retry {
        open: "Previous attempt failed",
        reason: why.to_owned(),
    })
}

/// One seat's work, `input` already carrying its seat, its folder and whether it resumes ([`seat_loop`]), with what
/// it said kept in its row. The seat stays `working` until the caller calls [`finish`], so a stop before that resumes
/// it. A seat out of its rounds is marked failed and ends [`MemberEnd::Failed`].
pub(crate) async fn work_seat<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    mut input: StarlingInput,
    slot: i64,
) -> Result<MemberEnd, Stop> {
    let task = cx.task.id;
    let report = cx.order.delivers == "report";
    let effort = input.effort.clone();
    let working = MemberPatch {
        state: Some(MemberState::Working),
        ..Default::default()
    };
    set(st, task, slot, working).await;
    let worker = st.pipeline.worker.clone();
    let changes = (!report).then(|| input.cwd.clone());
    let call = move |l: &Launch, retry: Option<detect::Retry>| -> WorkFuture<'static, Said> {
        let mut call = input.clone();
        call.model = l.model.clone();
        call.effort = l.effort.clone();
        call.key = l.key;
        call.retry = retry;
        // Told once: the next attempt follows this one.
        input.resumed = false;
        let worker = worker.clone();
        Box::pin(async move {
            if report {
                worker.report(call).await.map(|o| Said {
                    gist: format!("{}\n{}\n{}", o.summary, o.delivery, o.needs_user),
                    summary: o.summary,
                    delivery: o.delivery,
                    handoff: o.handoff,
                    needs_user: o.needs_user,
                    question: o.question,
                    backlog: o.backlog,
                    reply: o.reply,
                    ..Default::default()
                })
            } else {
                worker.build(call).await.map(|b| Said {
                    gist: format!("{}\n{}", b.summary, b.needs_user),
                    summary: b.summary,
                    checks: b.checks,
                    commit_message: b.commit_message,
                    handoff: b.handoff,
                    needs_user: b.needs_user,
                    question: b.question,
                    backlog: b.backlog,
                    reply: b.reply,
                    ..Default::default()
                })
            }
        })
    };
    match seat_loop(st, cx, slot, "starling", &effort, changes, call).await? {
        Ok(out) => {
            set(st, task, slot, kept(&out)).await;
            Ok(MemberEnd::Done)
        }
        Err(why) => failed(st, task, slot, why).await,
    }
}

/// One seat's call with its retries, made by `call` under the launch it is given (its seat's model, role and process
/// key) and with why it is retried. The call is judged on the seat's own runs (`changes` is the worktree whose change
/// a build is judged by); a flagged or failed call is retried a model tier up on the seat's own rounds, never the
/// review's. Ok(Err(why)) when the seat is out of its rounds; a question for the owner, or a run that must block,
/// stops the whole order.
pub(crate) async fn seat_loop<S, F>(
    st: &AppState<S>,
    cx: &OrderCtx,
    slot: i64,
    role: &'static str,
    effort: &str,
    changes: Option<PathBuf>,
    mut call: F,
) -> Result<Result<Said, String>, Stop>
where
    S: Store,
    F: FnMut(&Launch, Option<detect::Retry>) -> WorkFuture<'static, Said>,
{
    let task = cx.task.id;
    let member = st
        .store
        .members(task)
        .await
        .map_err(|e| Stop::Blocked(format!("The order's starlings could not be read: {e}")))?
        .into_iter()
        .find(|m| m.slot == slot)
        .ok_or_else(|| Stop::Blocked(format!("Seat {slot} of the order is missing")))?;
    let mut seat = Seat::new(slot, &member.model, &cx.order.model).marked(cx);
    let mut round = member.rounds;
    let mut retry = None;
    let mut gate = StarlingGate::new(effort);
    loop {
        let mut set = Launch::member(cx.p.id, task, slot, role, &seat.model, effort);
        set.escalated_from = seat.escalated_from();
        set.rerouted_from = seat.rerouted_from();
        let launch = gate.launch(st, &set).await?;
        let built_in = changes.as_deref().filter(|_| cx.git);
        let before = match built_in {
            Some(wt) => worktree_state(wt, &cx.folder, &cx.links).await,
            None => None,
        };
        // Kept until a call answers: a call the limit cuts and moves goes on with the same reason.
        let (out, found) = match call(&launch, retry.clone()).await {
            Ok(o) => {
                retry = None;
                let (change, untouched) = match built_in {
                    Some(wt) => {
                        let change =
                            judged_change(wt, &cx.folder, &cx.task.base_sha, &cx.links).await;
                        let after = worktree_state(wt, &cx.folder, &cx.links).await;
                        (change, before.is_some() && before == after)
                    }
                    None => (None, false),
                };
                let answer = Answer {
                    summary: &o.summary,
                    gist: o.gist.clone(),
                    diff: change.as_deref(),
                    untouched,
                    asked: !o.needs_user.is_empty(),
                };
                let found = judge(st, &launch, &o.reply, answer).await;
                (o, found)
            }
            Err(e) => {
                let broke = matches!(e, CallError::Failed(_));
                match failure(st, &launch, Some(&mut round), cx.limit, e).await {
                    Ok(note) => {
                        retry = Some(note);
                        seat.escalate(st, cx, "its call failed").await;
                        continue;
                    }
                    // A call that broke is tried again on the seat's own rounds, like a flagged run.
                    Err(Stop::Blocked(why)) if broke => {
                        match spend(st, task, slot, &mut round, cx.limit, &why).await {
                            Ok(note) => {
                                retry = Some(note);
                                seat.escalate(st, cx, "its call failed").await;
                                continue;
                            }
                            Err(why) => return Ok(Err(why)),
                        }
                    }
                    Err(Stop::AtCap(why)) => return Ok(Err(why)),
                    // Cut by the limit and moved: the seat goes on elsewhere, on none of its rounds.
                    Err(stop) => {
                        gate.after(st, &set, &launch, stop).await?;
                        continue;
                    }
                }
            }
        };
        if let Some(stop) = halt_on(st, cx.p.id, task, &launch.model).await {
            return Err(stop);
        }
        if seat.reroute(st, cx, &found).await? {
            continue;
        }
        match reroute(st, &launch, &mut round, cx.limit, &found).await {
            Ok(Some(note)) => {
                retry = Some(note);
                let why = format!("its run was flagged as {}", found.outcome.as_str());
                seat.escalate(st, cx, &why).await;
                continue;
            }
            Ok(None) => {}
            Err(Stop::AtCap(why)) => return Ok(Err(why)),
            Err(stop) => return Err(stop),
        }
        propose(st, cx.p.id, &out.backlog).await;
        if !out.needs_user.is_empty() {
            return Err(Stop::Waiting(
                "starling",
                Box::new(Question::new(&out.needs_user, out.question)),
            ));
        }
        return Ok(Ok(out));
    }
}

/// Work several seats at once: `start` gives each seat's work. The first runs in the order's own place in the
/// scheduler; each other one that runs at the same time takes a place of its own ([`crate::pipeline::Pipeline::reserve`]),
/// so the limit on processes at once holds, and one that finds none waits for a seat to end. The first stop kills
/// every seat's call and cancels the others, whose seats stay `working` to resume next time; it is returned.
pub(crate) async fn run_seats<S, F, Fut>(
    st: &AppState<S>,
    cx: &OrderCtx,
    slots: Vec<i64>,
    start: F,
) -> Result<Vec<(i64, MemberEnd)>, Stop>
where
    S: Store,
    F: Fn(AppState<S>, OrderCtx, i64) -> Fut,
    Fut: Future<Output = Result<MemberEnd, Stop>> + Send + 'static,
{
    let task = cx.task.id;
    let mut pending: VecDeque<i64> = slots.into();
    let mut running = tokio::task::JoinSet::new();
    let mut own_taken = false;
    let mut ends = Vec::new();
    loop {
        while let Some(&slot) = pending.front() {
            let place = if own_taken {
                match st.pipeline.reserve(claude::member_key(task, slot), cx.p.id) {
                    Some(p) => Some(p),
                    None => break,
                }
            } else {
                own_taken = true;
                None
            };
            pending.pop_front();
            let own = place.is_none();
            let work = start(st.clone(), cx.clone(), slot);
            running.spawn(async move {
                let held = place;
                let end = work.await;
                drop(held);
                (slot, own, end)
            });
        }
        let Some(joined) = running.join_next().await else {
            break;
        };
        let stop = match joined {
            Ok((slot, own, Ok(end))) => {
                if own {
                    own_taken = false;
                }
                ends.push((slot, end));
                continue;
            }
            Ok((_, _, Err(stop))) => stop,
            Err(e) => Stop::Blocked(format!("A starling's run of the order broke: {e}")),
        };
        // Nothing of the others may go on, and they resume next time: their work is cancelled first, so a call killed
        // next is never taken for a failure of theirs, then their calls stop.
        running.abort_all();
        claude::kill_task(&st.pipeline.procs, task);
        running.shutdown().await;
        return Err(stop);
    }
    ends.sort_by_key(|(slot, _)| *slot);
    Ok(ends)
}
