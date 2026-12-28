//! The owner's board: one card per piece with the one state it is in, why, and what a glance needs. Everything the
//! panel shows is worked out here from what the core stores; the panel deduces nothing and no text decides a state.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;

use serde::{Deserialize, Serialize};

use crate::db::{Sqlite, now_ms};
use crate::usage::UsageTotals;
use crate::work::{Task, WorkStore};

/// A done piece the owner has not looked at leaves the board after this long.
pub const DONE_STAYS_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// The drawings an objective may have on its cards.
pub const ICONS: &[&str] = &["house", "compass", "sliders", "star", "shield", "bolt"];

/// How much a piece is worth to the owner; empty when nobody said.
pub const VALUES: &[&str] = &["", "high", "medium", "low"];

/// The one state of a piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Running,
    NeedsYou,
    Next,
    Waiting,
    Paused,
    Done,
    Dropped,
}

/// Why a piece is not moving; `None` when nothing holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    None,
    YourAnswer,
    YourGo,
    AnotherPiece,
    UsageLimit,
    ProjectCap,
    YouAsked,
    Failure,
    /// A model or the computer is not ready.
    Machine,
}

/// Where a piece stands in a stretch of its way through the company.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Leg {
    Todo,
    Part,
    Now,
    Done,
}

/// Plan, build, quality, security and telling the owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Way {
    pub plan: Leg,
    pub build: Leg,
    pub quality: Leg,
    pub security: Leg,
    pub told: Leg,
}

/// How many times each check went over an order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Passes {
    pub built: i64,
    pub head: i64,
    pub quality: i64,
    pub security: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OrderCard {
    pub id: i64,
    pub code: String,
    pub title: String,
    pub state: State,
    /// The pipeline's stage while it runs: who has it now.
    pub stage: String,
    pub specialty: String,
    pub starlings: i64,
    pub model: String,
    pub songs: Vec<String>,
    pub passes: Passes,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Card {
    pub id: i64,
    pub title: String,
    pub summary: String,
    /// Once it is finished, how the owner sees it or tries it, and the page of the panel it is on, if any.
    pub how: String,
    pub screen: String,
    pub objective: Option<i64>,
    pub state: State,
    pub reason: Reason,
    /// When a pause ends by itself.
    pub until: Option<i64>,
    /// The decision it waits for.
    pub decision: Option<i64>,
    pub phase: String,
    /// One order is enough for it.
    pub small: bool,
    pub department: String,
    pub value: String,
    /// Its place among the ones that go next, from 1.
    pub place: Option<i64>,
    pub way: Way,
    pub done_orders: i64,
    pub total_orders: i64,
    pub orders: Vec<OrderCard>,
    /// Starlings at work on it now.
    pub starlings: i64,
    pub waits_for: Vec<i64>,
    pub unlocks: Vec<i64>,
    /// Orders that went back to a starling after a review.
    pub redone: i64,
    pub minutes: i64,
    pub cost_usd: f64,
    pub paid_usd: f64,
    pub runs: i64,
    /// Who it comes from: `owner` (a request of theirs), `lead`, `direction` or `team`.
    pub origin: &'static str,
    pub request: Option<Asked>,
    pub branch: String,
    pub created_at: i64,
    pub changed_at: i64,
}

/// The owner's request a piece comes from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Asked {
    pub number: i64,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Objective {
    pub id: i64,
    pub title: String,
    pub icon: String,
    pub state: String,
}

/// How many pieces are in each state; the done ones count all, on the board or not.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Pulse {
    pub running: i64,
    pub needs_you: i64,
    pub next: i64,
    pub waiting: i64,
    pub paused: i64,
    pub done: i64,
}

/// What the landscape of Today says: needing the owner goes before anything wrong, and that before a pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mood {
    Needs,
    Wrong,
    Paused,
    Well,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Board {
    pub mood: Mood,
    /// Why the whole project is paused, and until when.
    pub reason: Reason,
    pub until: Option<i64>,
    pub starlings: i64,
    /// Decisions that wait for the owner, without the ones that hold nothing up.
    pub questions: i64,
    pub pulse: Pulse,
    pub objectives: Vec<Objective>,
    /// Why the queue goes in this order, once Product has put it.
    pub ordered: Option<crate::upkeep::QueueOrder>,
    pub cards: Vec<Card>,
}

/// The panel's pages a finished piece may be seen on.
pub const SCREENS: &[&str] = &[
    "today",
    "chat",
    "decisions",
    "board",
    "backlog",
    "team",
    "docs",
    "usage",
    "settings",
];

/// What the owner's words for a piece are, and where it goes.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Words {
    pub title: Option<String>,
    pub summary: Option<String>,
    /// What the owner has once it is finished, how to see it and the page it is on (empty for none).
    pub result: Option<String>,
    pub how: Option<String>,
    pub screen: Option<String>,
    pub objective: Option<i64>,
    pub value: Option<String>,
    pub rank: Option<i64>,
}

/// An order's own facts, next to its task.
#[derive(Debug, Clone, Default, sqlx::FromRow)]
struct OrderFacts {
    task_id: i64,
    position: i64,
    specialty: String,
    starlings: i64,
    model: String,
    songs: String,
}

/// Everything a card is worked out from.
struct Facts {
    tasks: Vec<Task>,
    orders: HashMap<i64, OrderFacts>,
    usage: HashMap<i64, UsageTotals>,
    passes: HashMap<i64, Passes>,
    /// Which piece waits for which, only while the other is open.
    waits: HashMap<i64, Vec<i64>>,
    asked: HashMap<i64, Asked>,
    autorun: bool,
    now: i64,
}

const CHECKING: &[&str] = &["head_review", "visto", "examining", "ruling", "checking"];

fn finished(t: &Task) -> bool {
    t.state == "done" || t.state == "cancelled"
}

/// Why the core holds a task that could otherwise go on, from the marks the core itself writes.
fn held(t: &Task, now: i64) -> Option<(Reason, Option<i64>)> {
    let why = crate::protocol::pause(t)?;
    let until = t.paused_until.filter(|u| *u > now);
    match (why["reason"].as_str()?, why["goes_on"].as_str()?) {
        ("you_asked", _) => Some((Reason::YouAsked, None)),
        ("failure", _) => Some((Reason::Failure, None)),
        ("usage_limit", "by_hand") => Some((Reason::ProjectCap, until)),
        ("usage_limit", _) => Some((Reason::UsageLimit, until)),
        ("machine", _) => Some((Reason::Machine, until)),
        // What waits for the owner's answer is not paused: it is the owner's turn.
        _ => None,
    }
}

fn asks_owner(t: &Task) -> Option<Reason> {
    if t.stage == "proposed" && !finished(t) {
        return Some(Reason::YourGo);
    }
    (!finished(t) && (t.blocked_by_decision.is_some() || t.state == "waiting_user"))
        .then_some(Reason::YourAnswer)
}

/// The one state of a piece with its orders, why, and until when.
fn state_of(
    piece: &Task,
    orders: &[&Task],
    waits: bool,
    autorun: bool,
    now: i64,
) -> (State, Reason, Option<i64>) {
    match piece.state.as_str() {
        "done" => return (State::Done, Reason::None, None),
        "cancelled" => return (State::Dropped, Reason::None, None),
        _ => {}
    }
    let all = || std::iter::once(piece).chain(orders.iter().copied());
    if all().any(|t| t.state == "working") {
        return (State::Running, Reason::None, None);
    }
    if let Some(why) = all().find_map(asks_owner) {
        return (State::NeedsYou, why, None);
    }
    if let Some((why, until)) = all().filter(|t| !finished(t)).find_map(|t| held(t, now)) {
        return (State::Paused, why, until);
    }
    if waits {
        return (State::Waiting, Reason::AnotherPiece, None);
    }
    if !autorun {
        return (State::Paused, Reason::YouAsked, None);
    }
    (State::Next, Reason::None, None)
}

fn way_of(piece: &Task, orders: &[&Task]) -> Way {
    if piece.state == "done" {
        return Way {
            plan: Leg::Done,
            build: Leg::Done,
            quality: Leg::Done,
            security: Leg::Done,
            told: Leg::Done,
        };
    }
    let live: Vec<&&Task> = orders.iter().filter(|o| o.state != "cancelled").collect();
    let done = live.iter().filter(|o| o.state == "done").count();
    let at = |stages: &[&str]| {
        live.iter()
            .any(|o| o.state == "working" && stages.contains(&o.stage.as_str()))
    };
    let whole = !live.is_empty() && done == live.len();
    let plan = match (live.is_empty(), piece.state.as_str()) {
        (false, _) => Leg::Done,
        (true, "working") => Leg::Now,
        _ => Leg::Todo,
    };
    let checking = at(CHECKING);
    let guarding = at(&["vigia"]);
    let working = live.iter().any(|o| o.state == "working");
    let build = if whole {
        Leg::Done
    } else if working && !checking && !guarding {
        Leg::Now
    } else if done > 0 || working {
        Leg::Part
    } else {
        Leg::Todo
    };
    let after = |now: bool| match (now, whole, done > 0) {
        (true, ..) => Leg::Now,
        (_, true, _) => Leg::Done,
        (_, _, true) => Leg::Part,
        _ => Leg::Todo,
    };
    Way {
        plan,
        build,
        quality: after(checking),
        security: after(guarding),
        told: Leg::Todo,
    }
}

fn origin(t: &Task) -> &'static str {
    if t.request_id.is_some() {
        return "owner";
    }
    match t.created_by.as_str() {
        "user" | "owner" => "owner",
        "lead" => "lead",
        "direction" => "direction",
        _ => "team",
    }
}

fn first_of(owner: &str, team: &str) -> String {
    if owner.trim().is_empty() {
        team.trim().to_owned()
    } else {
        owner.trim().to_owned()
    }
}

fn cards(f: &Facts) -> Vec<Card> {
    let mut children: BTreeMap<i64, Vec<&Task>> = BTreeMap::new();
    for t in &f.tasks {
        if let Some(p) = t.parent_id {
            children.entry(p).or_default().push(t);
        }
    }
    let mut unlocks: HashMap<i64, Vec<i64>> = HashMap::new();
    for (task, others) in &f.waits {
        for o in others {
            unlocks.entry(*o).or_default().push(*task);
        }
    }
    let none = Vec::new();
    f.tasks
        .iter()
        .filter(|t| t.parent_id.is_none())
        .map(|p| {
            let orders = children.get(&p.id).unwrap_or(&none);
            let waits_for = f.waits.get(&p.id).cloned().unwrap_or_default();
            let (state, reason, until) =
                state_of(p, orders, !waits_for.is_empty(), f.autorun, f.now);
            let live: Vec<&&Task> = orders.iter().filter(|o| o.state != "cancelled").collect();
            let mut spent = UsageTotals::default();
            for t in std::iter::once(p).chain(orders.iter().copied()) {
                if let Some(u) = f.usage.get(&t.id) {
                    spent.runs += u.runs;
                    spent.cost_usd += u.cost_usd;
                    spent.paid_usd += u.paid_usd;
                    spent.duration_ms += u.duration_ms;
                }
            }
            let facts = |id: i64| f.orders.get(&id).cloned().unwrap_or_default();
            let mut unlocked = unlocks.remove(&p.id).unwrap_or_default();
            unlocked.sort_unstable();
            Card {
                id: p.id,
                title: first_of(&p.owner_title, &p.title),
                // What it brings, and once it is finished, what the owner has.
                summary: if p.state == "done" {
                    first_of(&p.owner_result, &p.owner_summary)
                } else {
                    p.owner_summary.trim().to_owned()
                },
                how: p.owner_try.trim().to_owned(),
                screen: p.owner_screen.clone(),
                objective: p.objective_id,
                state,
                reason,
                until,
                decision: std::iter::once(p)
                    .chain(orders.iter().copied())
                    .filter(|t| !finished(t))
                    .find_map(|t| t.blocked_by_decision),
                phase: p.phase.clone(),
                small: p.size == "small",
                department: p.department.clone(),
                value: p.value.clone(),
                place: None,
                way: way_of(p, orders),
                done_orders: live.iter().filter(|o| o.state == "done").count() as i64,
                total_orders: live.len() as i64,
                orders: live
                    .iter()
                    .map(|o| {
                        let x = facts(o.id);
                        let (state, ..) = state_of(o, &[], false, f.autorun, f.now);
                        OrderCard {
                            id: o.id,
                            code: format!("W-{}.{}", p.id, x.position),
                            title: first_of(&o.owner_title, &o.title),
                            state,
                            stage: o.stage.clone(),
                            specialty: x.specialty,
                            starlings: x.starlings,
                            model: x.model,
                            songs: x.songs.split_whitespace().map(str::to_owned).collect(),
                            passes: f.passes.get(&o.id).copied().unwrap_or_default(),
                            cost_usd: f.usage.get(&o.id).map_or(0.0, |u| u.cost_usd),
                        }
                    })
                    .collect(),
                starlings: live
                    .iter()
                    .filter(|o| o.state == "working")
                    .map(|o| facts(o.id).starlings.max(1))
                    .sum(),
                waits_for,
                unlocks: unlocked,
                redone: live
                    .iter()
                    .filter(|o| {
                        f.passes
                            .get(&o.id)
                            .is_some_and(|x| x.built > facts(o.id).starlings.max(1))
                    })
                    .count() as i64,
                minutes: spent.duration_ms / 60_000,
                cost_usd: spent.cost_usd,
                paid_usd: spent.paid_usd,
                runs: spent.runs,
                origin: origin(p),
                request: p.request_id.and_then(|r| f.asked.get(&r).cloned()),
                branch: p.branch.clone(),
                created_at: p.created_at,
                changed_at: p.state_changed_at,
            }
        })
        .collect()
}

/// Put the cards in the order the board shows them: what runs, what needs the owner, the queue as it will go, what
/// waits, what is paused and what is done, newest first.
fn arrange(cards: &mut [Card], rank: &HashMap<i64, i64>) {
    let group = |c: &Card| match c.state {
        State::Running => 0,
        State::NeedsYou => 1,
        State::Next => 2,
        State::Waiting => 3,
        State::Paused => 4,
        State::Done => 5,
        State::Dropped => 6,
    };
    cards.sort_by_key(|c| {
        let queue = if matches!(c.state, State::Done | State::Dropped) {
            (0, -c.changed_at)
        } else {
            // The scheduler finishes what it began before it starts anything new.
            (
                i64::from(c.total_orders == 0),
                rank.get(&c.id).copied().unwrap_or(i64::MAX),
            )
        };
        (group(c), queue, c.id)
    });
    let mut place = 0;
    for c in cards.iter_mut().filter(|c| c.state == State::Next) {
        place += 1;
        c.place = Some(place);
    }
}

pub trait CardStore: Clone + Send + Sync + 'static {
    /// The owner's board of a project; `all` brings back the done pieces that left it.
    fn owner_board(
        &self,
        project: i64,
        all: bool,
    ) -> impl Future<Output = Result<Board, sqlx::Error>> + Send;
    /// Say a piece or an order in the owner's words, and where it goes. False when there is no such task.
    fn set_words(
        &self,
        task: i64,
        words: &Words,
    ) -> impl Future<Output = Result<bool, sqlx::Error>> + Send;
    /// The owner saw a done piece: it leaves the board.
    fn seen(&self, task: i64) -> impl Future<Output = Result<bool, sqlx::Error>> + Send;
    /// Add an objective of the project, or find the one with that title.
    fn objective(
        &self,
        project: i64,
        title: &str,
        icon: &str,
    ) -> impl Future<Output = Result<Objective, sqlx::Error>> + Send;
}

impl CardStore for Sqlite {
    async fn owner_board(&self, project: i64, all: bool) -> Result<Board, sqlx::Error> {
        let now = now_ms();
        let tasks = self.tasks(project).await?;
        let autorun: bool = sqlx::query_scalar("SELECT autorun FROM projects WHERE id = ?")
            .bind(project)
            .fetch_one(&self.pool)
            .await?;
        let orders: Vec<OrderFacts> = sqlx::query_as(
            "SELECT w.task_id, w.position, w.specialty, w.starlings, w.model, w.songs
             FROM work_orders w JOIN tasks t ON t.id = w.task_id WHERE t.project_id = ?",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        let runs: Vec<(i64, String, i64)> = sqlx::query_as(
            "SELECT task_id, role, count(*) FROM runs
             WHERE project_id = ? AND task_id IS NOT NULL AND outcome = 'ok' GROUP BY task_id, role",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        let mut passes: HashMap<i64, Passes> = HashMap::new();
        for (task, role, n) in runs {
            let p = passes.entry(task).or_default();
            match role.as_str() {
                "starling" => p.built += n,
                "head_review" => p.head += n,
                "visto" => p.quality += n,
                "vigia" => p.security += n,
                _ => {}
            }
        }
        let links: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT d.task_id, d.depends_on FROM task_dependencies d
             JOIN tasks t ON t.id = d.task_id JOIN tasks o ON o.id = d.depends_on
             WHERE t.project_id = ? AND t.parent_id IS NULL AND t.state NOT IN ('done', 'cancelled')
               AND NOT (o.state = 'cancelled' OR (o.state = 'done' AND o.integration NOT IN ('pending', 'failed')))
             ORDER BY d.depends_on",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        let mut waits: HashMap<i64, Vec<i64>> = HashMap::new();
        for (task, on) in links {
            waits.entry(task).or_default().push(on);
        }
        // A question of the parity list holds nothing up: the owner answers it whenever they like.
        let questions: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM decisions WHERE project_id = ? AND state <> 'decided' AND kind <> ? AND drafting = 0",
        )
        .bind(project)
        .bind(crate::work::PARITY)
        .fetch_one(&self.pool)
        .await?;
        let objectives = sqlx::query_as(
            "SELECT id, title, icon, state FROM objectives WHERE project_id = ? ORDER BY id",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        let asked: Vec<(i64, i64, String)> = sqlx::query_as(
            "SELECT id, number, coalesce(nullif(trim(owner_title), ''), title) FROM requests WHERE project_id = ?",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        let rank: HashMap<i64, i64> = tasks
            .iter()
            .filter_map(|t| t.rank.map(|r| (t.id, r)))
            .collect();
        let gone: HashSet<i64> = tasks
            .iter()
            .filter(|t| {
                t.state == "done"
                    && (t.seen_at.is_some() || t.state_changed_at < now - DONE_STAYS_MS)
            })
            .map(|t| t.id)
            .collect();
        let usage = self.task_usage(project).await?.into_iter().collect();
        let facts = Facts {
            tasks,
            orders: orders.into_iter().map(|o| (o.task_id, o)).collect(),
            usage,
            passes,
            waits,
            asked: asked
                .into_iter()
                .map(|(id, number, title)| (id, Asked { number, title }))
                .collect(),
            autorun,
            now,
        };
        let mut list = cards(&facts);
        arrange(&mut list, &rank);
        let count = |s: State| list.iter().filter(|c| c.state == s).count() as i64;
        let pulse = Pulse {
            running: count(State::Running),
            needs_you: count(State::NeedsYou),
            next: count(State::Next),
            waiting: count(State::Waiting),
            paused: count(State::Paused),
            done: count(State::Done),
        };
        let starlings = list.iter().map(|c| c.starlings).sum();
        let stop = list
            .iter()
            .find(|c| {
                c.state == State::Paused
                    && matches!(c.reason, Reason::UsageLimit | Reason::ProjectCap)
            })
            .map(|c| (c.reason, c.until))
            .filter(|_| pulse.running == 0);
        let failed = list.iter().any(|c| c.reason == Reason::Failure);
        let (mood, reason, until) = if questions > 0 || pulse.needs_you > 0 {
            (Mood::Needs, Reason::YourAnswer, None)
        } else if failed {
            (Mood::Wrong, Reason::Failure, None)
        } else if !autorun {
            (Mood::Paused, Reason::YouAsked, None)
        } else if let Some((why, until)) = stop {
            (Mood::Paused, why, until)
        } else {
            (Mood::Well, Reason::None, None)
        };
        if !all {
            list.retain(|c| c.state != State::Dropped && !gone.contains(&c.id));
        }
        Ok(Board {
            mood,
            reason,
            until,
            starlings,
            questions,
            pulse,
            objectives,
            ordered: crate::upkeep::UpkeepStore::queue_order(self, project).await?,
            cards: list,
        })
    }

    async fn set_words(&self, task: i64, w: &Words) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "UPDATE tasks SET owner_title = coalesce(?2, owner_title), owner_summary = coalesce(?3, owner_summary),
               objective_id = coalesce(?4, objective_id), value = coalesce(?5, value), rank = coalesce(?6, rank),
               owner_result = coalesce(?7, owner_result), owner_try = coalesce(?8, owner_try),
               owner_screen = coalesce(?9, owner_screen)
             WHERE id = ?1",
        )
        .bind(task)
        .bind(w.title.as_deref().map(str::trim))
        .bind(w.summary.as_deref().map(str::trim))
        .bind(w.objective)
        .bind(w.value.as_deref())
        .bind(w.rank)
        .bind(w.result.as_deref().map(str::trim))
        .bind(w.how.as_deref().map(str::trim))
        .bind(w.screen.as_deref())
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    async fn seen(&self, task: i64) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "UPDATE tasks SET seen_at = ? WHERE id = ? AND state = 'done' AND seen_at IS NULL",
        )
        .bind(now_ms())
        .bind(task)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    async fn objective(
        &self,
        project: i64,
        title: &str,
        icon: &str,
    ) -> Result<Objective, sqlx::Error> {
        sqlx::query_as(
            "INSERT INTO objectives(project_id, title, icon, created_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(project_id, title) DO UPDATE SET icon = excluded.icon
             RETURNING id, title, icon, state",
        )
        .bind(project)
        .bind(title.trim())
        .bind(icon)
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: i64, state: &str, stage: &str) -> Task {
        Task {
            id,
            state: state.into(),
            stage: stage.into(),
            title: format!("T{id}"),
            ..Task::default()
        }
    }
    fn state(p: &Task, orders: &[&Task]) -> (State, Reason) {
        let (s, r, _) = state_of(p, orders, false, true, 1000);
        (s, r)
    }

    #[test]
    fn a_piece_has_one_state_and_says_why() {
        let piece = task(1, "todo", "ordered");
        assert_eq!(state(&piece, &[]), (State::Next, Reason::None));
        let working = task(2, "working", "building");
        let mut asked = task(3, "blocked", "blocked");
        asked.blocked_by_decision = Some(9);
        assert_eq!(state(&piece, &[&working, &asked]).0, State::Running);
        assert_eq!(
            state(&piece, &[&asked]),
            (State::NeedsYou, Reason::YourAnswer)
        );
        let broken = task(4, "blocked", "blocked");
        assert_eq!(state(&piece, &[&broken]), (State::Paused, Reason::Failure));
        assert_eq!(
            state(&task(5, "todo", "proposed"), &[]),
            (State::NeedsYou, Reason::YourGo)
        );
        assert_eq!(state(&task(6, "paused", ""), &[]).1, Reason::YouAsked);
        let (s, r, _) = state_of(&piece, &[], true, true, 0);
        assert_eq!((s, r), (State::Waiting, Reason::AnotherPiece));
        let (s, r, _) = state_of(&piece, &[], false, false, 0);
        assert_eq!((s, r), (State::Paused, Reason::YouAsked));
    }

    #[test]
    fn a_limit_says_until_when_and_a_word_in_the_outcome_says_nothing() {
        let mut t = task(1, "todo", "queued");
        t.outcome = "unfinished, blocked, TODO, paused".into();
        assert_eq!(state(&t, &[]), (State::Next, Reason::None));
        t.pause_reason = "limit|5000|five_hour".into();
        t.paused_until = Some(5000);
        assert_eq!(
            state_of(&t, &[], false, true, 1000),
            (State::Paused, Reason::UsageLimit, Some(5000))
        );
    }

    #[test]
    fn the_way_shows_who_has_it_now() {
        let piece = task(1, "todo", "ordered");
        let (done, review) = (task(2, "done", "done"), task(3, "working", "visto"));
        let w = way_of(&piece, &[&done, &review]);
        assert_eq!(
            (w.plan, w.build, w.quality, w.security, w.told),
            (Leg::Done, Leg::Part, Leg::Now, Leg::Part, Leg::Todo)
        );
        assert_eq!(way_of(&task(1, "done", "done"), &[]).told, Leg::Done);
        assert_eq!(way_of(&task(1, "working", "ordering"), &[]).plan, Leg::Now);
    }

    #[tokio::test]
    async fn the_board_says_a_piece_in_the_owners_words_and_lets_go_of_what_was_seen() {
        use crate::db::{NewProject, ProjectStore};
        use crate::pipeline::PipelineStore;
        use crate::work::NewTask;
        let (db, dir) = crate::db::tests::store("cards-board").await;
        let new = NewProject {
            name: "p".into(),
            description: String::new(),
            folder: None,
        };
        let p = db.create_project(new).await.unwrap().id;
        let task = |title: &str, after: Vec<i64>, value: &str| NewTask {
            title: title.into(),
            after_new: after,
            value: value.into(),
            ..NewTask::default()
        };
        let ids = db
            .file_tasks(
                p,
                "",
                &[
                    task("A", vec![], ""),
                    task("B", vec![1], "high"),
                    task("C", vec![], ""),
                ],
                false,
            )
            .await
            .unwrap();
        let goal = db.objective(p, "The whole company", "house").await.unwrap();
        let words = Words {
            title: Some("Qué hacer sin uso".into()),
            summary: Some("Eliges tú.".into()),
            objective: Some(goal.id),
            ..Words::default()
        };
        assert!(db.set_words(ids[0], &words).await.unwrap());
        assert!(!db.set_words(9999, &words).await.unwrap());
        let sooner = Words {
            rank: Some(1),
            ..Words::default()
        };
        db.set_words(ids[2], &sooner).await.unwrap();
        PipelineStore::set_autorun(&db, Some(p), true)
            .await
            .unwrap();
        let b = db.owner_board(p, false).await.unwrap();
        assert_eq!((b.mood, b.pulse.next, b.pulse.waiting), (Mood::Well, 2, 1));
        let shown: Vec<(i64, State, Option<i64>)> =
            b.cards.iter().map(|c| (c.id, c.state, c.place)).collect();
        assert_eq!(
            shown,
            [
                (ids[2], State::Next, Some(1)),
                (ids[0], State::Next, Some(2)),
                (ids[1], State::Waiting, None),
            ]
        );
        let a = &b.cards[1];
        assert_eq!(
            (a.title.as_str(), a.summary.as_str(), a.objective),
            ("Qué hacer sin uso", "Eliges tú.", Some(goal.id))
        );
        assert_eq!(a.unlocks, [ids[1]]);
        assert_eq!(b.cards[2].waits_for, [ids[0]]);

        db.set_task_state(ids[2], "done").await.unwrap();
        assert_eq!(db.owner_board(p, false).await.unwrap().cards.len(), 3);
        assert!(db.seen(ids[2]).await.unwrap() && !db.seen(ids[2]).await.unwrap());
        let b = db.owner_board(p, false).await.unwrap();
        assert_eq!((b.cards.len(), b.pulse.done), (2, 1));
        assert_eq!(db.owner_board(p, true).await.unwrap().cards.len(), 3);
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
