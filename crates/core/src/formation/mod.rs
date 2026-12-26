//! How the starlings of one work order work together: its formation (solo, parallel, chorus, debate or relay), the
//! seat each starling has in it, and the brakes every formation shares: a round cap, proof for serious findings,
//! settled points never reopened, the bar agreed at the start, a more capable model after a failed round and the
//! head's ruling at the cap ([`brakes`], [`ruling`]).
//!
//! A relay ([`relay`]) runs its legs one after another in the piece's worktree, each reading the last one's handoff;
//! a parallel order ([`parallel`]) runs its parts at the same time, each change in a worktree of its own that the core
//! merges into the piece's worktree in part order. A chorus ([`chorus`]) has several starlings do the same order on
//! their own, each examines the others' attempts and the one with the fewest proven serious faults is kept. A debate
//! ([`debate`]) has two starlings argue the head's two positions in two turns, the head rules, and the ruling is
//! built. Each starling is a run of its own ([`member`]), and whatever the formation, the order's change is reviewed
//! and committed once.

pub mod brakes;
pub(crate) mod chorus;
pub(crate) mod debate;
pub(crate) mod git;
pub(crate) mod member;
pub(crate) mod parallel;
pub mod prompt;
pub(crate) mod refusal;
pub(crate) mod relay;
pub(crate) mod ruling;
pub mod store;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub use store::FormationStore;

use crate::api::{AppState, Store};
use crate::db::Project;
use crate::orders::WorkOrderView;
use crate::orders::fit::{MAX_STARLINGS, Offered, clip};
use crate::orders::prompt::StarlingInput;
use crate::pipeline::{BuildOut, Done, Stop};
use crate::settings::Effective;
use crate::work::Task;

/// How an order's starlings run, as the engine runs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Solo,
    Parallel,
    Chorus,
    Debate,
    Relay,
}

/// The shape an order runs in: a parallel order needs two parts or more and a debate its two positions, or they run
/// solo.
pub fn shape(order: &WorkOrderView) -> Shape {
    match order.formation.as_str() {
        "parallel" if order.parts.len() >= 2 => Shape::Parallel,
        "chorus" => Shape::Chorus,
        "debate" if order.positions.len() == 2 => Shape::Debate,
        "relay" => Shape::Relay,
        _ => Shape::Solo,
    }
}

/// The seats of an order, one per starling: each on its model in `models`, or the order's when the head gave none.
/// A parallel order's seats carry their parts, a debate's its two positions, and a relay's their leg's text, empty
/// when the head gave none. A chorus's candidates all do the whole order.
pub fn seats(order: &WorkOrderView) -> Vec<NewMember> {
    let model = |i: usize| {
        order
            .models
            .get(i)
            .map(|m| m.trim())
            .filter(|m| !m.is_empty())
            .unwrap_or(order.model.trim())
            .to_owned()
    };
    match shape(order) {
        Shape::Solo => vec![NewMember {
            slot: 1,
            kind: MemberKind::Solo,
            model: model(0),
            ..Default::default()
        }],
        Shape::Parallel => order
            .parts
            .iter()
            .take(MAX_STARLINGS as usize)
            .enumerate()
            .map(|(i, part)| NewMember {
                slot: i as i64 + 1,
                kind: MemberKind::Part,
                model: model(i),
                title: part.title.clone(),
                brief: part.what.clone(),
                files: part.files.clone(),
            })
            .collect(),
        Shape::Chorus => (0..order.starlings.clamp(2, MAX_STARLINGS) as usize)
            .map(|i| NewMember {
                slot: i as i64 + 1,
                kind: MemberKind::Candidate,
                model: model(i),
                ..Default::default()
            })
            .collect(),
        Shape::Debate => order
            .positions
            .iter()
            .take(2)
            .enumerate()
            .map(|(i, position)| NewMember {
                slot: i as i64 + 1,
                kind: MemberKind::Position,
                model: model(i),
                brief: position.clone(),
                ..Default::default()
            })
            .collect(),
        Shape::Relay => (0..order.starlings.clamp(2, MAX_STARLINGS) as usize)
            .map(|i| NewMember {
                slot: i as i64 + 1,
                kind: MemberKind::Leg,
                model: model(i),
                brief: order.legs.get(i).cloned().unwrap_or_default(),
                ..Default::default()
            })
            .collect(),
    }
}

/// Seat every starling of the order on its first model; a seat already taken keeps what it has (its model after a
/// move up, what it did). A seat with no model is left out: it runs on the order's.
pub(crate) async fn seat_all<S: Store>(st: &AppState<S>, cx: &OrderCtx) {
    let seats: Vec<NewMember> = seats(&cx.order)
        .into_iter()
        .filter(|s| !s.model.is_empty())
        .collect();
    if seats.is_empty() {
        return;
    }
    if let Err(e) = st.store.seat_members(cx.task.id, &seats).await {
        crate::steps::note(format!("task {}: seats not stored: {e}", cx.task.id));
    }
}

/// Work the order in its formation. The round cap of any starling is [`Stop::AtCap`], for the head to rule on.
pub(crate) async fn run<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: StarlingInput,
) -> Result<Done, Stop> {
    match shape(&cx.order) {
        Shape::Relay => relay::run(st, cx, base).await,
        Shape::Parallel => parallel::run(st, cx, base).await,
        Shape::Chorus => chorus::run(st, cx, base).await,
        Shape::Debate => debate::run(st, cx, base).await,
        Shape::Solo => solo(st, cx, base, 1).await,
    }
}

/// The order worked by one starling, in seat `slot`: the solo flow, a report or a change.
pub(crate) async fn solo<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    base: StarlingInput,
    slot: i64,
) -> Result<Done, Stop> {
    let mut seat = Seat::of(st, cx, slot).await;
    if cx.order.delivers == "report" {
        crate::pipeline::report(st, cx, &mut seat, base).await
    } else {
        crate::pipeline::change_loop(st, cx, &mut seat, base, None).await
    }
}

/// A debate's ruling as a report order delivers it: the ruling, then the dissent.
pub(crate) fn ruled_delivery(ruling: &str, dissent: &str) -> String {
    let mut text = format!("Ruling\n\n{}", ruling.trim());
    if !dissent.trim().is_empty() {
        text.push_str(&format!("\n\nDissent\n\n{}", dissent.trim()));
    }
    text
}

/// What the order's starlings said, for the head's ruling at the cap and the commit it accepts.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Said {
    pub summary: String,
    pub commit_message: String,
    pub delivery: String,
}

/// What the order's starlings said, as one: the solo starling's, a relay's legs (its last delivery), a parallel
/// order's parts (their deliveries joined in part order), a chorus's kept attempt, or a debate's builder (and its
/// ruling, for a report).
pub(crate) async fn said<S: Store>(st: &AppState<S>, cx: &OrderCtx) -> Said {
    let members = st.store.members(cx.task.id).await.unwrap_or_default();
    let seat = |pick: &dyn Fn(&Member) -> bool| {
        members
            .iter()
            .find(|m| pick(m))
            .map(|m| Said {
                summary: m.summary.clone(),
                commit_message: m.commit_message.clone(),
                delivery: m.delivery.clone(),
            })
            .unwrap_or_default()
    };
    match shape(&cx.order) {
        Shape::Solo => seat(&|m| m.slot == 1),
        Shape::Chorus => seat(&|m| m.state == MemberState::Kept),
        Shape::Debate => {
            // Read again: the ruling came after the order started this run.
            let order = st.store.work_order(cx.task.id).await.ok().flatten();
            let order = order.as_ref().unwrap_or(&cx.order);
            let builder = order.kept_slot.unwrap_or(1);
            let mut said = seat(&|m| m.slot == builder);
            said.delivery = if order.ruling.trim().is_empty() {
                String::new()
            } else {
                ruled_delivery(&order.ruling, &order.dissent)
            };
            said
        }
        shape => {
            let whole = merged_build(shape, &members);
            let delivery = match shape {
                Shape::Parallel => joined_deliveries(&members),
                _ => last_delivery(&members),
            };
            Said {
                summary: whole.summary,
                commit_message: whole.commit_message,
                delivery,
            }
        }
    }
}

/// Whether a seat has finished its work.
fn finished(m: &Member) -> bool {
    matches!(m.state, MemberState::Done | MemberState::Merged)
}

/// How a seat is named in what the order says: «Leg 2», «Part 1 «Parser»».
fn seat_name(m: &Member) -> String {
    match m.kind {
        MemberKind::Part if !m.title.trim().is_empty() => {
            format!("Part {} «{}»", m.slot, m.title.trim())
        }
        MemberKind::Part => format!("Part {}", m.slot),
        MemberKind::Leg => format!("Leg {}", m.slot),
        MemberKind::Candidate => format!("Candidate {}", m.slot),
        MemberKind::Position => format!("Side {}", m.slot),
        _ => format!("Starling {}", m.slot),
    }
}

/// The finished work of several seats as one answer, in seat order: each seat's summary and checks under its name.
/// A relay's commit message is its last leg's (each leg continues the last); a parallel order's is the first part's
/// first line, with the other parts' first lines in its body.
pub(crate) fn merged_build(shape: Shape, members: &[Member]) -> BuildOut {
    let done: Vec<&Member> = members.iter().filter(|m| finished(m)).collect();
    let joined = |f: fn(&Member) -> &str| {
        done.iter()
            .filter(|m| !f(m).trim().is_empty())
            .map(|m| format!("{}: {}", seat_name(m), f(m).trim()))
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let first_lines: Vec<&str> = done
        .iter()
        .filter_map(|m| {
            m.commit_message
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
        })
        .collect();
    let commit_message = match shape {
        Shape::Parallel => match first_lines.split_first() {
            Some((first, [])) => (*first).to_owned(),
            Some((first, rest)) => {
                let body: Vec<String> = rest.iter().map(|l| format!("- {l}")).collect();
                format!("{first}\n\n{}", body.join("\n"))
            }
            None => String::new(),
        },
        _ => done
            .iter()
            .rev()
            .map(|m| m.commit_message.trim())
            .find(|m| !m.is_empty())
            .unwrap_or_default()
            .to_owned(),
    };
    BuildOut {
        summary: joined(|m| &m.summary),
        checks: joined(|m| &m.checks),
        commit_message,
        ..Default::default()
    }
}

/// The deliveries of a parallel report's finished parts, each under its title, in part order.
pub(crate) fn joined_deliveries(members: &[Member]) -> String {
    members
        .iter()
        .filter(|m| finished(m) && !m.delivery.trim().is_empty())
        .map(|m| {
            let title = if m.title.trim().is_empty() {
                seat_name(m)
            } else {
                m.title.trim().to_owned()
            };
            format!("## {title}\n\n{}", m.delivery.trim())
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The last delivery a relay's finished legs gave: each leg returns the draft whole, continued.
pub(crate) fn last_delivery(members: &[Member]) -> String {
    members
        .iter()
        .rev()
        .filter(|m| finished(m))
        .map(|m| m.delivery.trim())
        .find(|d| !d.is_empty())
        .unwrap_or_default()
        .to_owned()
}

/// A finished report order: its delivery stored for the later orders of its piece.
pub(crate) async fn deliver<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    delivery: &str,
    summary: String,
) -> Result<Done, Stop> {
    if delivery.trim().is_empty() {
        return Err(Stop::AtCap("The report order delivered nothing.".into()));
    }
    st.store
        .set_delivery(cx.task.id, delivery.trim())
        .await
        .map_err(|e| Stop::Blocked(format!("The report could not be stored: {e}")))?;
    let summary = if summary.trim().is_empty() {
        clip(delivery.trim(), 300)
    } else {
        summary
    };
    Ok(Done {
        summary,
        branch: String::new(),
        cwd: cx.cwd.clone(),
        integrated: None,
    })
}

/// The folders of parts that a crash left behind for orders that are no longer open go, at startup. An open order
/// finds its parts' folders again when it resumes.
pub(crate) async fn sweep<S: Store>(st: &AppState<S>) {
    let root = st.pipeline.worktrees.clone();
    let Ok(entries) = std::fs::read_dir(&root) else {
        return;
    };
    for project in entries.flatten().filter_map(|e| {
        e.file_name()
            .to_string_lossy()
            .strip_prefix('p')
            .and_then(|n| n.parse::<i64>().ok())
    }) {
        let Ok(Some(p)) = st.store.project(project).await else {
            continue;
        };
        let folder = PathBuf::from(p.folder.unwrap_or_default());
        let mut open = std::collections::HashMap::new();
        for t in st.store.tasks(project).await.unwrap_or_default() {
            open.insert(
                t.id,
                matches!(t.state.as_str(), "todo" | "working" | "blocked"),
            );
        }
        let stale = git::stale_members(&root, project, &|order| {
            open.get(&order).copied().unwrap_or(false)
        });
        for order in stale {
            for slot in 1..=crate::claude::MEMBER_SLOTS {
                for w in git::remove_member(&folder, &root, project, order, slot).await {
                    crate::steps::note(format!("task {order}: {w}"));
                }
            }
            crate::steps::note(format!("task {order}: the folders its parts left are gone"));
        }
    }
}

/// Where the order stands in its formation, kept for a restart; a failure only goes to the log.
pub(crate) async fn phase<S: Store>(st: &AppState<S>, cx: &OrderCtx, phase: &str) {
    if let Err(e) = st.store.set_phase(cx.task.id, phase).await {
        crate::steps::note(format!("task {}: phase not stored: {e}", cx.task.id));
    }
}

/// What one starling of an order is: the only one (solo), one part of a split (parallel), one of several attempts at
/// the same order (chorus), one side of a debate, or one leg of a relay.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MemberKind {
    #[default]
    Solo,
    Part,
    Candidate,
    Position,
    Leg,
}

impl MemberKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Solo => "solo",
            Self::Part => "part",
            Self::Candidate => "candidate",
            Self::Position => "position",
            Self::Leg => "leg",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "solo" => Self::Solo,
            "part" => Self::Part,
            "candidate" => Self::Candidate,
            "position" => Self::Position,
            "leg" => Self::Leg,
            _ => return None,
        })
    }
}

/// Where one starling of an order stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MemberState {
    #[default]
    Waiting,
    Working,
    Done,
    Failed,
    Merged,
    Kept,
    Discarded,
}

impl MemberState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Working => "working",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Merged => "merged",
            Self::Kept => "kept",
            Self::Discarded => "discarded",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "waiting" => Self::Waiting,
            "working" => Self::Working,
            "done" => Self::Done,
            "failed" => Self::Failed,
            "merged" => Self::Merged,
            "kept" => Self::Kept,
            "discarded" => Self::Discarded,
            _ => return None,
        })
    }
}

/// One starling of an order, as stored.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Member {
    pub task_id: i64,
    pub slot: i64,
    pub kind: MemberKind,
    /// The model it runs on now: escalation moves it.
    pub model: String,
    pub first_model: String,
    pub title: String,
    pub brief: String,
    pub files: Vec<String>,
    pub state: MemberState,
    pub rounds: i64,
    pub turns: i64,
    pub summary: String,
    pub checks: String,
    pub commit_message: String,
    pub delivery: String,
    pub rebuttal: String,
    pub handoff: String,
    pub shared: BTreeMap<String, String>,
    pub faults: i64,
    pub patch: String,
    pub note: String,
    /// The model the seat was moved off after a refusal; empty when it was not.
    pub rerouted_from: String,
    /// Why the seat was moved; empty when it was not.
    pub reroute_reason: String,
}

/// A seat to take.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewMember {
    pub slot: i64,
    pub kind: MemberKind,
    pub model: String,
    pub title: String,
    pub brief: String,
    pub files: Vec<String>,
}

/// What changes in a member; None leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct MemberPatch {
    pub state: Option<MemberState>,
    pub rounds: Option<i64>,
    pub turns: Option<i64>,
    pub summary: Option<String>,
    pub checks: Option<String>,
    pub commit_message: Option<String>,
    pub delivery: Option<String>,
    pub rebuttal: Option<String>,
    pub handoff: Option<String>,
    pub shared: Option<BTreeMap<String, String>>,
    pub faults: Option<i64>,
    pub patch: Option<String>,
    pub note: Option<String>,
}

/// What the flows of one order read.
#[derive(Clone)]
pub(crate) struct OrderCtx {
    pub p: Project,
    pub task: Task,
    pub piece: Task,
    pub order: WorkOrderView,
    pub eff: Vec<Effective>,
    pub folder: PathBuf,
    /// Where the order works: the piece's worktree, or the folder outside Git.
    pub cwd: PathBuf,
    pub branch: String,
    pub git: bool,
    pub links: Vec<String>,
    /// The order's rounds, never more than the house's.
    pub limit: i64,
    /// The models on offer: escalation never leaves them.
    pub offered: Vec<Offered>,
    /// The project is in manual mode: the owner rules at the cap.
    pub manual: bool,
    pub rules: Vec<String>,
    pub lessons: Vec<String>,
    /// The seats moved off a restricted model the owner agreed to leave, with the model each left: the first run of
    /// each records it, once ([`refusal::apply_approved`]).
    pub moved: Arc<Mutex<Vec<(i64, String)>>>,
}

impl OrderCtx {
    /// The restricted model a seat was moved off with the owner's agreement, once: the run that follows records it.
    pub fn take_moved(&self, slot: i64) -> Option<String> {
        let mut moved = self
            .moved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let at = moved.iter().position(|(s, _)| *s == slot)?;
        Some(moved.remove(at).1)
    }

    /// What the order is judged against: its bar, or its done_when for an order written before there was one.
    pub fn bar(&self) -> &str {
        if self.order.bar.trim().is_empty() {
            &self.task.done_when
        } else {
            &self.order.bar
        }
    }
}

/// The note an order gets, once, when its starling is on the most capable model of its kind on offer.
fn top_note(location: &str, model: &str) -> String {
    format!("no more capable {location} model of the same kind on offer: stays on {model}")
}

/// What the owner's `models.refusals` says to do with work a restricted model refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnRefusal {
    /// It moves to an unrestricted model at once.
    Reroute,
    /// The owner chooses for each refused part ([`refusal`]).
    Ask,
    /// It stays where it is: retried, then blocked.
    Never,
}

/// What the order's effective settings say to do with refused work; anything but `reroute` and `ask` is `never`.
pub(crate) fn on_refusal(cx: &OrderCtx) -> OnRefusal {
    match crate::pipeline::setting(&cx.eff, "models.refusals").as_str() {
        Some("reroute") => OnRefusal::Reroute,
        Some("ask") => OnRefusal::Ask,
        _ => OnRefusal::Never,
    }
}

/// The unrestricted model work goes to when it moves: the most capable one that works with tools and is not vetoed.
/// It runs where that model runs, which is on this machine, even when the order was to run remotely. None when no
/// such model is on offer; the core's log says so.
pub(crate) fn unrestricted_target(cx: &OrderCtx, model: &str) -> Option<String> {
    let task = cx.task.id;
    let vetoes = crate::vigia::vetoes(&crate::pipeline::setting(&cx.eff, "vigia.vetoes"));
    let to = crate::vigia::first_unrestricted(&vetoes).map(|m| m.model_ref);
    if to.is_none() {
        crate::steps::note(format!(
            "task {task}: refused by {model}: not moved, no unrestricted model is on offer"
        ));
    }
    to.map(str::to_owned)
}

/// The unrestricted model a run on `model` that `f` judged goes to instead, when it goes to one: the run was refused,
/// its model is restricted, the owner's `models.refusals` says `reroute`, the order breaks no veto of work, and an
/// unrestricted model that works with tools is not vetoed ([`unrestricted_target`]). Any doubt keeps the work where
/// it is: it is retried and then blocks, as a refusal always was.
pub(crate) async fn unrestricted_for<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    model: &str,
    f: &crate::detect::Finding,
) -> Option<String> {
    if on_refusal(cx) != OnRefusal::Reroute || !may_move(st, cx, model, f).await {
        return None;
    }
    unrestricted_target(cx, model)
}

/// Where a review of the order that `f` judged refused runs again: on the unrestricted model a seat of the order was
/// moved to after a refusal (by the setting or with the owner's agreement), when one was and the review ran on a
/// restricted model ([`may_move`] says when work may move). `never` keeps it where it is.
pub(crate) async fn review_rerouted<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    model: &str,
    f: &crate::detect::Finding,
) -> Option<String> {
    if f.outcome != crate::detect::Outcome::Refusal || on_refusal(cx) == OnRefusal::Never {
        return None;
    }
    let to = st
        .store
        .members(cx.task.id)
        .await
        .ok()?
        .into_iter()
        .find(|m| !m.rerouted_from.trim().is_empty())
        .map(|m| m.model)?;
    may_move(st, cx, model, f).await.then_some(to)
}

/// Whether refused work on `model` may leave it, whatever the owner's setting says about how: the run was refused,
/// its model is restricted and the order breaks no veto of work. The core's log says why not; a veto that cannot be
/// judged keeps the work where it is.
pub(crate) async fn may_move<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    model: &str,
    f: &crate::detect::Finding,
) -> bool {
    if f.outcome != crate::detect::Outcome::Refusal || !crate::providers::restricted(model) {
        return false;
    }
    let task = cx.task.id;
    match crate::vigia_judge::order_clear(st, task).await {
        Ok(clear) => {
            if !clear {
                crate::steps::note(format!(
                    "task {task}: refused by {model}: not moved, the order breaks a veto of work"
                ));
            }
            clear
        }
        Err(e) => {
            crate::steps::note(format!(
                "task {task}: refused by {model}: not moved, the order's vetoes cannot be judged: {e}"
            ));
            false
        }
    }
}

/// A seat of the order on another model: the seat as the order lays it out, or a solo one when it has none.
fn seat_on(cx: &OrderCtx, slot: i64, model: &str) -> NewMember {
    let seat = seats(&cx.order)
        .into_iter()
        .find(|s| s.slot == slot)
        .unwrap_or_else(|| NewMember {
            slot,
            kind: MemberKind::Solo,
            ..Default::default()
        });
    NewMember {
        model: model.to_owned(),
        ..seat
    }
}

/// A seat moves off the restricted model `from` that refused it to the unrestricted `to`: the seat, the order's note
/// and its history say so in one go, or nothing changes. A move that is not on record is not made: a restart would
/// put the work back on the model that refused it.
pub(crate) async fn move_seat<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
    slot: i64,
    from: &str,
    to: &str,
    why: &str,
) -> Result<(), sqlx::Error> {
    st.store
        .reroute(cx.task.id, &seat_on(cx, slot, to), from, why)
        .await?;
    crate::steps::note(format!(
        "task {}: seat {slot} refused by {from}: moved to {to}",
        cx.task.id
    ));
    st.emit("tasks", cx.p.id, serde_json::json!({}));
    Ok(())
}

/// One starling's seat: the model it runs on, moved up a tier after each failed round (brake 4), or to an
/// unrestricted model when a restricted one refused its work.
pub(crate) struct Seat {
    pub slot: i64,
    pub model: String,
    /// The model it was just moved up from: the next run records it, once.
    from: Option<String>,
    /// Visto's lenses that asked for the fixes it is making: they alone look at them.
    pub look_again: Vec<crate::visto::Lens>,
    /// The restricted model it was just moved off after a refusal: the next run records it, once.
    off: Option<String>,
}

impl Seat {
    /// A seat on this model, or on `fallback` (the order's) when it has none.
    pub(crate) fn new(slot: i64, model: &str, fallback: &str) -> Self {
        let model = if model.trim().is_empty() {
            fallback
        } else {
            model
        };
        Self {
            slot,
            model: model.trim().to_owned(),
            from: None,
            look_again: Vec::new(),
            off: None,
        }
    }

    /// The order's seat `slot` as stored ([`seat_all`] took it), so a restart keeps a move up or off a model.
    pub(crate) async fn of<S: Store>(st: &AppState<S>, cx: &OrderCtx, slot: i64) -> Self {
        let model = st
            .store
            .members(cx.task.id)
            .await
            .unwrap_or_default()
            .into_iter()
            .find(|m| m.slot == slot)
            .map(|m| m.model)
            .unwrap_or_default();
        Self::new(slot, &model, &cx.order.model).marked(cx)
    }

    /// The seat as the order left it after a move the owner agreed to: its next run records the model it left.
    pub(crate) fn marked(mut self, cx: &OrderCtx) -> Self {
        self.off = cx.take_moved(self.slot);
        self
    }

    /// The model the next run was moved up from, if it was; said once.
    pub(crate) fn escalated_from(&mut self) -> String {
        self.from.take().unwrap_or_default()
    }

    /// The restricted model the next run was moved off after a refusal, if it was; said once.
    pub(crate) fn rerouted_from(&mut self) -> String {
        self.off.take().unwrap_or_default()
    }

    /// After a refusal the seat's work moves to an unrestricted model, when [`unrestricted_for`] finds one: the
    /// seat, the order's note and its history say so in one go, and the next run records the model it left. The move
    /// spends no round. False when the work stays where it is. Under `ask` the order stops instead, blocked by the
    /// owner's decision on this part ([`refusal::ask`]).
    pub(crate) async fn reroute<S: Store>(
        &mut self,
        st: &AppState<S>,
        cx: &OrderCtx,
        f: &crate::detect::Finding,
    ) -> Result<bool, Stop> {
        let to = match on_refusal(cx) {
            OnRefusal::Never => return Ok(false),
            OnRefusal::Ask => return refusal::ask(st, cx, self, f).await.map(|()| false),
            OnRefusal::Reroute => match unrestricted_for(st, cx, &self.model, f).await {
                Some(to) => to,
                None => return Ok(false),
            },
        };
        if let Err(e) = move_seat(st, cx, self.slot, &self.model, &to, &f.reason).await {
            crate::steps::note(format!(
                "task {}: refused by {}: not moved, the move cannot be stored: {e}",
                cx.task.id, self.model
            ));
            return Ok(false);
        }
        self.off = Some(std::mem::replace(&mut self.model, to));
        Ok(true)
    }

    /// After a failed round the next attempt runs on the next tier up among the models on offer, of the same kind
    /// and where the order runs; at the top it stays, and the order's note says so once.
    pub(crate) async fn escalate<S: Store>(&mut self, st: &AppState<S>, cx: &OrderCtx, why: &str) {
        let task = cx.task.id;
        // A seat moved to an unrestricted model after a refusal runs where that model runs, not where the order said.
        let location = if crate::providers::restricted(&self.model) {
            cx.order.location.trim()
        } else {
            crate::orders::fit::location_of(&cx.offered, &self.model).unwrap_or_default()
        };
        match brakes::next_tier(&cx.offered, &self.model, location) {
            Some(next) => {
                let to = next.model_ref.clone();
                if let Err(e) = st
                    .store
                    .escalate(task, self.slot, &self.model, &to, why)
                    .await
                {
                    crate::steps::note(format!("task {task}: escalation not stored: {e}"));
                }
                crate::steps::note(format!(
                    "task {task}: starling moves from {} to {to}: {why}",
                    self.model
                ));
                self.from = Some(std::mem::replace(&mut self.model, to));
                st.emit("tasks", cx.p.id, serde_json::json!({}));
            }
            None => {
                let location = if location.is_empty() {
                    "remote"
                } else {
                    location
                };
                let line = top_note(location, &self.model);
                if let Err(e) = st.store.note_order(task, &line).await {
                    crate::steps::note(format!("task {task}: note not stored: {e}"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_kind_reads_back_what_it_writes() {
        for k in [
            MemberKind::Solo,
            MemberKind::Part,
            MemberKind::Candidate,
            MemberKind::Position,
            MemberKind::Leg,
        ] {
            assert_eq!(MemberKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(MemberKind::parse("swarm"), None);
    }

    #[test]
    fn a_member_state_reads_back_what_it_writes() {
        for s in [
            MemberState::Waiting,
            MemberState::Working,
            MemberState::Done,
            MemberState::Failed,
            MemberState::Merged,
            MemberState::Kept,
            MemberState::Discarded,
        ] {
            assert_eq!(MemberState::parse(s.as_str()), Some(s));
        }
        assert_eq!(MemberState::parse("lost"), None);
    }
}
