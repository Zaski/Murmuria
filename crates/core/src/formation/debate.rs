//! A debate: two starlings argue the two positions the head wrote, each a run of its own, in exactly two turns. In
//! the first each writes its proposal without seeing the other's; in the second each reads the other's proposal and
//! writes one rebuttal. There is never a third turn. Then the head rules (`Worker::arbitrate`): the ruling and the
//! dissent are stored with the order and recorded as a decision, decided by Murmuria in autopilot, or waiting for the
//! owner in manual mode with the order blocked by it. A report order delivers the ruling; a change order has the
//! starling of the side the ruling follows build it through the solo flow, with every brake. A restart goes on from
//! the last turn taken, or from the ruling.

use serde_json::json;

use super::brakes::{self, DebateFacts};
use super::member::{MemberEnd, Said, run_seats, seat_loop, set};
use super::prompt::{ArbitrateInput, ArbitrateOut, DebateInput, Turn, Verdict};
use super::store::DebateRuled;
use super::{Member, MemberKind, MemberPatch, MemberState, OrderCtx, ruling};
use crate::api::{AppState, Store};
use crate::detect;
use crate::orders::fit::{DEBATE_TURNS, clip};
use crate::orders::prompt::StarlingInput;
use crate::pipeline::{
    Done, Ending, Launch, Stop, WorkFuture, failure, halt_on, patch, record, setting, settled_for,
    stage,
};

/// How a retried ruling opens.
const RETRY_RULING: &str = "Previous attempt gave no usable ruling.";

fn report(cx: &OrderCtx) -> bool {
    cx.order.delivers == "report"
}

/// The debate's two sides, in seat order.
async fn sides<S: Store>(st: &AppState<S>, cx: &OrderCtx) -> Result<[Member; 2], Stop> {
    let all: Vec<Member> = st
        .store
        .members(cx.task.id)
        .await
        .map_err(|e| Stop::Blocked(format!("The debate's sides could not be read: {e}")))?
        .into_iter()
        .filter(|m| m.kind == MemberKind::Position)
        .collect();
    <[Member; 2]>::try_from(all)
        .map_err(|_| Stop::Blocked("The debate does not have exactly two sides".into()))
}

pub(crate) async fn run<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: StarlingInput,
) -> Result<Done, Stop> {
    let task = cx.task.id;
    let mut cx = cx.clone();
    if matches!(cx.order.phase.as_str(), "" | "members") {
        super::phase(st, &cx, "members").await;
        patch(st, task, stage("debating")).await;
        for turn in 1..=DEBATE_TURNS {
            take_turn(st, &cx, &base, turn).await?;
        }
        super::phase(st, &cx, "arbitrating").await;
        cx.order.phase = "arbitrating".into();
    }
    if cx.order.phase == "arbitrating" && cx.order.ruling.trim().is_empty() {
        let (ruling, dissent, kept) = arbitrate(st, &cx).await?;
        cx.order.ruling = ruling;
        cx.order.dissent = dissent;
        cx.order.kept_slot = Some(kept);
    }
    build(st, &cx, base).await
}

/// The owner chose on the head's ruling (manual mode): drop ends the order; build has the ruling built.
pub(crate) async fn owner_ruled<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    verdict: Verdict,
    note: &str,
    base: StarlingInput,
) -> Result<Done, Stop> {
    if verdict == Verdict::Drop {
        return ruling::apply_verdict(st, cx, verdict, note).await;
    }
    // Applied once: a restart from here builds, and never reads this verdict as one at the round cap.
    st.store
        .clear_verdict(cx.task.id)
        .await
        .map_err(|e| Stop::Blocked(format!("The owner's choice could not be stored: {e}")))?;
    let mut cx = cx.clone();
    cx.order.verdict.clear();
    cx.order.verdict_note.clear();
    build(st, &cx, base).await
}

/// After the ruling: a report delivers it; a change has the side the ruling follows build it.
async fn build<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: StarlingInput,
) -> Result<Done, Stop> {
    let ruling = cx.order.ruling.trim().to_owned();
    if report(cx) {
        let delivery = super::ruled_delivery(&ruling, &cx.order.dissent);
        return super::deliver(st, cx, &delivery, clip(&ruling, 300)).await;
    }
    super::phase(st, cx, "reviewing").await;
    let builder = cx.order.kept_slot.unwrap_or(1).clamp(1, 2);
    let base = StarlingInput { ruling, ..base };
    super::solo(st, cx, base, builder).await
}

/// One turn of both sides, at the same time: each side that has not taken it yet does now. A side out of its rounds
/// leaves a placeholder for its turn, so the debate still goes on.
async fn take_turn<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: &StarlingInput,
    turn: i64,
) -> Result<(), Stop> {
    let both = sides(st, cx).await?;
    let due: Vec<i64> = both
        .iter()
        .filter(|m| m.turns == turn - 1)
        .map(|m| m.slot)
        .collect();
    let base = base.clone();
    run_seats(st, cx, due, move |st, cx, slot| {
        let (me, other) = if both[0].slot == slot {
            (both[0].clone(), both[1].clone())
        } else {
            (both[1].clone(), both[0].clone())
        };
        let turn_of = if turn == 1 {
            Turn::Proposal
        } else {
            Turn::Rebuttal {
                own: me.delivery.clone(),
                other: other.delivery.clone(),
            }
        };
        let base = base.clone();
        async move { side_turn(&st, &cx, &base, &me, turn, turn_of).await }
    })
    .await
    .map(|_| ())
}

/// One side's turn: its call judged and retried on the side's own rounds, a model tier up after a failed one, and
/// what it argued kept in its seat with the turn taken.
async fn side_turn<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: &StarlingInput,
    me: &Member,
    number: i64,
    turn: Turn,
) -> Result<MemberEnd, Stop> {
    let (task, slot) = (cx.task.id, me.slot);
    let working = MemberPatch {
        state: Some(MemberState::Working),
        ..Default::default()
    };
    set(st, task, slot, working).await;
    let input = DebateInput {
        task: cx.task.clone(),
        order: cx.order.clone(),
        what: cx.task.objective.clone(),
        bar: cx.bar().to_owned(),
        inputs: base.inputs.clone(),
        songs: base.songs.clone(),
        rules: cx.rules.clone(),
        lessons: cx.lessons.clone(),
        preferences: base.preferences.clone(),
        position: me.brief.clone(),
        side: slot,
        turn,
        cwd: cx.cwd.clone(),
        ..Default::default()
    };
    let worker = st.pipeline.worker.clone();
    let call = move |l: &Launch, retry: Option<detect::Retry>| -> WorkFuture<'static, Said> {
        let i = DebateInput {
            model: l.model.clone(),
            effort: l.effort.clone(),
            key: l.key,
            retry,
            ..input.clone()
        };
        let worker = worker.clone();
        Box::pin(async move {
            worker.debate(i).await.map(|o| Said {
                gist: format!("turn {number}\n{}", o.argument),
                summary: o.argument.clone(),
                delivery: o.argument,
                reply: o.reply,
                ..Default::default()
            })
        })
    };
    let (text, note, end) =
        match seat_loop(st, cx, slot, "debater", &base.effort, None, call).await? {
            Ok(out) if !out.delivery.trim().is_empty() => {
                (out.delivery.trim().to_owned(), None, MemberEnd::Done)
            }
            Ok(_) => {
                let why = "the side argued nothing".to_owned();
                (
                    placeholder(number),
                    Some(why.clone()),
                    MemberEnd::Failed(why),
                )
            }
            Err(why) => (
                placeholder(number),
                Some(why.clone()),
                MemberEnd::Failed(why),
            ),
        };
    if let Some(why) = &note {
        crate::steps::note(format!("task {task}: side {slot} turn {number}: {why}"));
    }
    let taken = MemberPatch {
        turns: Some(number),
        delivery: (number == 1).then(|| text.clone()),
        rebuttal: (number == 2).then(|| text.clone()),
        state: Some(if number >= DEBATE_TURNS {
            MemberState::Done
        } else {
            MemberState::Waiting
        }),
        note: note.map(|n| clip(&n, 600)),
        ..Default::default()
    };
    set(st, task, slot, taken).await;
    Ok(end)
}

/// What a side that could not take its turn leaves in its place.
fn placeholder(turn: i64) -> String {
    if turn == 1 {
        "(no proposal)".into()
    } else {
        "(no rebuttal)".into()
    }
}

/// The head rules the debate on head.model, retried once without spending the order's rounds; a head that gives no
/// ruling twice leaves the first side's proposal as the ruling. The ruling, the dissent and the side that builds it
/// are stored, and the ruling is recorded as a decision: decided by Murmuria in autopilot, or waiting for the owner
/// in manual mode ([`Stop::Ruled`]).
async fn arbitrate<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
) -> Result<(String, String, i64), Stop> {
    let task = &cx.task;
    patch(st, task.id, stage("arbitrating")).await;
    let both = sides(st, cx).await?;
    let positions = [both[0].brief.clone(), both[1].brief.clone()];
    let proposals = [both[0].delivery.clone(), both[1].delivery.clone()];
    let model = setting(&cx.eff, "head.model")
        .as_str()
        .unwrap_or("opus")
        .to_owned();
    let effort = crate::settings::effort_flag(&setting(&cx.eff, "head.effort"));
    let language = st.store.piece_language(cx.piece.id).await.ok().flatten();
    let mut input = ArbitrateInput {
        task: task.clone(),
        order: cx.order.clone(),
        what: task.objective.clone(),
        bar: cx.bar().to_owned(),
        rules: cx.rules.clone(),
        lessons: cx.lessons.clone(),
        settled: settled_for(st, task.id)
            .await
            .iter()
            .map(brakes::Settled::line)
            .collect(),
        positions: positions.clone(),
        proposals: proposals.clone(),
        rebuttals: [both[0].rebuttal.clone(), both[1].rebuttal.clone()],
        owner_language: crate::orders::owner_language(language, &cx.eff),
        head: cx.order.head.clone(),
        manual: cx.manual,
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
    let mut ruled = None;
    for _ in 0..2 {
        let launch = Launch::seated(cx.p.id, task.id, "head", &seat, &effort);
        input.model = launch.model.clone();
        input.effort = launch.effort.clone();
        match st.pipeline.worker.arbitrate(input.clone()).await {
            Ok(o) => {
                record(st, &launch, &o.reply, true, Ending::default()).await;
                if !o.ruling.trim().is_empty() {
                    ruled = Some(o);
                    break;
                }
                input.retry = Some(detect::Retry {
                    open: RETRY_RULING,
                    reason: "the ruling was empty".into(),
                });
            }
            Err(e) => match failure(st, &launch, None, cx.limit, e).await {
                Ok(note) => input.retry = Some(note),
                Err(Stop::Blocked(reason)) => {
                    input.retry = Some(detect::Retry {
                        open: RETRY_RULING,
                        reason,
                    });
                }
                Err(stop) => return Err(stop),
            },
        }
    }
    if let Some(stop) = halt_on(st, cx.p.id, task.id, &seat.model).await {
        return Err(stop);
    }
    let out = match ruled {
        Some(o) => o,
        None => {
            let note = "the head gave no ruling: the first side's proposal is built";
            let _ = st.store.note_order(task.id, note).await;
            crate::steps::note(format!("task {}: {note}", task.id));
            ArbitrateOut {
                ruling: proposals[0].clone(),
                dissent: proposals[1].clone(),
                sided_with: 1,
                summary: "The head gave no ruling.".into(),
                ..Default::default()
            }
        }
    };
    let kept = out.sided_with.clamp(1, 2);
    let facts = DebateFacts {
        order_code: cx.order.code.clone(),
        piece_title: cx.piece.title.clone(),
        task_id: task.id,
        head: cx.order.head.clone(),
        positions,
        ruling: out.ruling.clone(),
        dissent: out.dissent.clone(),
    };
    let decision = brakes::debate_decision(&facts, &out, cx.manual);
    // The ruling and its decision together: a restart past this point never rules again, and finds both.
    let ruled = DebateRuled {
        ruling: &out.ruling,
        dissent: &out.dissent,
        kept_slot: kept,
    };
    let id = st
        .store
        .record_debate(task, &decision, &ruled, cx.manual)
        .await
        .map_err(|e| Stop::Blocked(format!("The head's ruling could not be recorded: {e}")))?;
    let side = if out.sided_with == 0 {
        "a mix of both sides".to_owned()
    } else {
        format!("side {}", out.sided_with)
    };
    let said = format!("the head ruled for {side}: {}", out.summary.trim());
    crate::steps::note(format!("task {}: {said} (decision {id})", task.id));
    let _ = st
        .store
        .add_task_event(task.id, "debate_ruled", &clip(&said, 600))
        .await;
    st.emit("decisions", cx.p.id, json!({}));
    if cx.manual {
        return Err(Stop::Ruled(id));
    }
    Ok((out.ruling, out.dissent, kept))
}
