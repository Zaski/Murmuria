//! A part a restricted model refused, when the owner's `models.refusals` says `ask`: the order stops, blocked by one
//! decision that asks whether to move the part to an unrestricted model or to leave it. Moving it is the owner's
//! choice for each part; the answer, by the option's effect and never by its words, either lets the order go on with
//! the part moved ([`apply_approved`], when the order runs again) or drops the order as a ruling would.

use serde::{Deserialize, Serialize};

use super::prompt::Verdict;
use super::{OrderCtx, Seat};
use crate::api::{AppState, Store};
use crate::orders::fit::clip;
use crate::pipeline::Stop;
use crate::work::{Decision, NewDecision, NewOption};

/// The effect of the option that moves the part.
const REROUTE: &str = "reroute";
/// The effect of the option that leaves it: the order is cancelled, as a dropped ruling does.
const DROP: &str = "drop_order";
/// How much of the refusal's reason the decision quotes.
const REASON_CHARS: usize = 600;

/// A part refused while the owner chooses what to do with it, as the order keeps it (`work_orders.refusal`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Refusal {
    /// The seat whose work was refused.
    pub slot: i64,
    /// The restricted model that refused it.
    pub model: String,
    /// Why, as the run said it.
    pub reason: String,
    /// The decision that asks.
    pub decision: i64,
    /// The owner chose to move the part: it moves when the order runs again.
    pub approved: bool,
}

impl Refusal {
    /// The refusal an order keeps; None when it keeps none.
    pub fn parse(stored: &str) -> Option<Self> {
        serde_json::from_str(stored).ok()
    }

    pub fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// What the order calls the part: its code, and the seat's title when the order has parts.
fn part_name(cx: &OrderCtx, slot: i64) -> String {
    let code = cx.order.code.trim();
    let seats = super::seats(&cx.order);
    match seats.iter().find(|s| s.slot == slot) {
        Some(s) if !s.title.trim().is_empty() => format!("{code}, {}", clip(s.title.trim(), 60)),
        Some(_) if seats.len() > 1 => format!("{code}, seat {slot}"),
        _ => code.to_owned(),
    }
}

/// The question for the owner: move the refused part to an unrestricted model, or leave it. The effects follow the
/// options' places ([`crate::work::REFUSAL_EFFECTS`]); Trina words it for the owner.
fn decision(cx: &OrderCtx, seat: &Seat, f: &crate::detect::Finding) -> NewDecision {
    let part = part_name(cx, seat.slot);
    let reason = clip(f.reason.trim(), REASON_CHARS);
    let mut context = format!("{} refused the work of {part}.", seat.model);
    if !reason.is_empty() {
        context.push_str(&format!("\n\nWhy, as it said it: {reason}"));
    }
    if !cx.order.why.trim().is_empty() {
        context.push_str(&format!("\n\n{}: {}", cx.order.code, cx.order.why.trim()));
    }
    NewDecision {
        title: format!("{part}: refused by {}, move it?", seat.model),
        summary: format!(
            "{} refused this part of the work. It can go to an unrestricted model, or this part can be left."
            , seat.model
        ),
        context,
        recommendation: "Moving it gets the part done by a model that will take it, at no cost to the rest of the order."
            .into(),
        group: cx.piece.title.trim().to_owned(),
        kind: "process".into(),
        asked_by: "starling".into(),
        options: vec![
            NewOption {
                label: "Move it to an unrestricted model".into(),
                summary: "An unrestricted model does this part and the order goes on.".into(),
                body: "The part is run again on the most capable unrestricted model on offer, on this machine, and \
                       the order's note says it was moved."
                    .into(),
                pros: "The part gets done; nothing else changes".into(),
                cons: "That model has fewer safeguards".into(),
                recommended: true,
                effect: REROUTE.into(),
                ..Default::default()
            },
            NewOption {
                label: "Leave this part".into(),
                summary: "The work order is cancelled and the part stays undone.".into(),
                body: "The order ends cancelled, its change is kept on it, and the piece goes on without it.".into(),
                pros: "Nothing leaves the restricted model".into(),
                cons: "The part is not done".into(),
                effect: DROP.into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

/// A seat's work was refused by `f` under `models.refusals` = `ask`: when it may move (a restricted model, no veto of
/// work broken, an unrestricted model on offer) the owner is asked once and the order blocks on the decision, which
/// is the `Err` (`Stop::Ruled`). `Ok` when the work stays where it is: the order retries and blocks as a refusal
/// always did. A question that cannot be stored is not asked.
pub(crate) async fn ask<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    seat: &Seat,
    f: &crate::detect::Finding,
) -> Result<(), Stop> {
    if !super::may_move(st, cx, &seat.model, f).await
        || super::unrestricted_target(cx, &seat.model).is_none()
    {
        return Ok(());
    }
    let refusal = Refusal {
        slot: seat.slot,
        model: seat.model.clone(),
        reason: clip(f.reason.trim(), REASON_CHARS),
        decision: 0,
        approved: false,
    };
    let task = cx.task.id;
    match st
        .store
        .ask_refusal(&cx.task, decision(cx, seat, f), refusal)
        .await
    {
        Ok(id) => {
            crate::steps::note(format!(
                "task {task}: seat {} refused by {}: the owner chooses (decision {id})",
                seat.slot, seat.model
            ));
            Err(Stop::Ruled(id))
        }
        Err(e) => {
            crate::steps::note(format!(
                "task {task}: refused by {}: not moved, the question cannot be stored: {e}",
                seat.model
            ));
            Ok(())
        }
    }
}

/// The owner answered a decision (an option, or words) that asks about a refused part: false when it is not one.
/// What it did is decided by the effect of the option chosen, if any: `reroute` lets the order go on with the part
/// moved, anything else (the other option, or an answer in words) drops the order. Trina is not called.
pub(crate) async fn owner_answered<S: Store>(st: &AppState<S>, d: &Decision) -> bool {
    match st.store.refusal_of(d.id).await {
        Ok(Some(_)) => {}
        Ok(None) => return false,
        Err(e) => {
            // The order stays blocked rather than running again on the model that refused it.
            crate::steps::note(format!("decision {}: refusal not read: {e}", d.id));
            return true;
        }
    }
    let moves = d
        .options
        .iter()
        .find(|o| Some(o.id) == d.chosen)
        .is_some_and(|o| o.effect == REROUTE);
    let done = if moves {
        st.store.approve_refusal(d.id).await
    } else {
        st.store
            .apply_owner_ruling(d.id, Verdict::Drop, &crate::api::decided_text(d))
            .await
    };
    match done {
        Ok(Some(t)) => {
            crate::steps::note(format!(
                "task {}: the owner {} the refused part (decision {})",
                t.id,
                if moves { "agreed to move" } else { "left" },
                d.id
            ));
            st.emit("tasks", t.project_id, serde_json::json!({"task": t}));
            st.emit("projects", t.project_id, serde_json::json!({}));
            st.pipeline.kick();
        }
        Ok(None) => crate::steps::note(format!(
            "decision {}: the refused part was answered already",
            d.id
        )),
        Err(e) => crate::steps::note(format!(
            "decision {}: the answer on the refused part was not applied: {e}",
            d.id
        )),
    }
    true
}

/// The order runs again after the owner agreed to move a refused part: the seat moves to the unrestricted model now
/// on offer and the first run after records the model it left. Everything is checked again, as it may have changed
/// while the owner decided: a veto of work or no unrestricted model blocks the order, with the agreement kept.
pub(crate) async fn apply_approved<S: Store>(st: &AppState<S>, cx: &OrderCtx) -> Result<(), Stop> {
    let Some(r) = Refusal::parse(&cx.order.refusal).filter(|r| r.approved) else {
        return Ok(());
    };
    let blocked = |why: String| {
        Stop::Blocked(format!(
            "The part the owner agreed to move stays put: {why}"
        ))
    };
    match crate::vigia_judge::order_clear(st, cx.task.id).await {
        Ok(true) => {}
        Ok(false) => return Err(blocked("the order breaks a veto of work".into())),
        Err(e) => {
            return Err(blocked(format!(
                "the order's vetoes cannot be judged ({e})"
            )));
        }
    }
    let Some(to) = super::unrestricted_target(cx, &r.model) else {
        return Err(blocked("no unrestricted model is on offer".into()));
    };
    super::move_seat(st, cx, r.slot, &r.model, &to, &r.reason)
        .await
        .map_err(|e| blocked(format!("the move cannot be stored ({e})")))?;
    cx.moved
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push((r.slot, r.model));
    Ok(())
}
