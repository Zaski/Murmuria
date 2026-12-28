//! A relay: its legs run one after another in the piece's worktree (or the folder outside Git), each a starling run
//! of its own that continues from the last leg's handoff, with its own leg's text when the head gave one. Nothing is
//! committed or reviewed between legs: after the last one the whole change goes through the lookout, the reviews and
//! one commit, as one answer. A report relay passes its draft from leg to leg, and the last leg's delivery is the
//! order's. A restart goes on from the first leg that is not done.

use super::member::{MemberEnd, finish, work_seat};
use super::{Member, MemberKind, MemberState, OrderCtx, Seat, Shape, merged_build};
use crate::api::{AppState, Store};
use crate::orders::prompt::{MemberBrief, StarlingInput};
use crate::pipeline::{Done, Stop, change_loop, halt_off_cap, patch, stage};

/// The legs of the order, in order.
async fn legs<S: Store>(st: &AppState<S>, cx: &OrderCtx) -> Result<Vec<Member>, Stop> {
    let legs: Vec<Member> = st
        .store
        .members(cx.task.id)
        .await
        .map_err(|e| Stop::Blocked(format!("The order's legs could not be read: {e}")))?
        .into_iter()
        .filter(|m| m.kind == MemberKind::Leg)
        .collect();
    if legs.is_empty() {
        return Err(Stop::Blocked("The relay has no legs".into()));
    }
    Ok(legs)
}

/// What leg `m` reads of its seat: its text, and what the leg before it handed over (with the draft so far, for a
/// report).
fn brief(m: &Member, of: i64, before: Option<&Member>) -> MemberBrief {
    MemberBrief {
        slot: m.slot,
        of,
        kind: MemberKind::Leg,
        brief: m.brief.clone(),
        handoff: before.map(|b| b.handoff.clone()).unwrap_or_default(),
        draft: before.map(|b| b.delivery.clone()).unwrap_or_default(),
        ..Default::default()
    }
}

pub(crate) async fn run<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: StarlingInput,
) -> Result<Done, Stop> {
    let report = cx.order.delivers == "report";
    let task = cx.task.id;
    if cx.order.phase != "reviewing" {
        super::phase(st, cx, "members").await;
        patch(
            st,
            task,
            stage(if report { "reporting" } else { "building" }),
        )
        .await;
        let of = legs(st, cx).await?.len() as i64;
        for k in 0..of as usize {
            // Read again each time: the leg before has just handed over.
            let all = legs(st, cx).await?;
            let leg = &all[k];
            match leg.state {
                MemberState::Done | MemberState::Merged => continue,
                MemberState::Failed => {
                    return Err(Stop::AtCap(format!(
                        "Leg {} of {of} failed: {}",
                        leg.slot, leg.note
                    )));
                }
                _ => {}
            }
            let input = StarlingInput {
                member: Some(brief(leg, of, k.checked_sub(1).map(|b| &all[b]))),
                // A leg cut short finds what it did in the worktree.
                resumed: leg.state == MemberState::Working,
                cwd: cx.cwd.clone(),
                ..base.clone()
            };
            crate::steps::note(format!("task {task}: leg {} of {of} starts", leg.slot));
            match work_seat(st, cx, input, leg.slot).await? {
                MemberEnd::Done => finish(st, task, leg.slot, Default::default()).await,
                MemberEnd::Failed(why) => {
                    return Err(Stop::AtCap(format!(
                        "Leg {} of {of} failed: {why}",
                        leg.slot
                    )));
                }
            }
        }
    }
    let all = legs(st, cx).await?;
    if report {
        let last = all.last().cloned().unwrap_or_default();
        return super::deliver(st, cx, &super::last_delivery(&all), last.summary).await;
    }
    super::phase(st, cx, "reviewing").await;
    // A small order goes from here straight to its commit: one stopped meanwhile stops here.
    if let Some(stop) = halt_off_cap(st, cx.p.id, task).await {
        return Err(stop);
    }
    let whole = merged_build(Shape::Relay, &all);
    // The last leg fixes what the reviews find: it saw the whole change come together.
    let last = all.last().map(|m| m.slot).unwrap_or(1);
    let mut seat = Seat::of(st, cx, last).await;
    change_loop(st, cx, &mut seat, base, Some(whole)).await
}
