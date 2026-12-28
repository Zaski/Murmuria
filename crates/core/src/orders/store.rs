//! Work orders in the database: a task row (its parent is the piece) plus a `work_orders` row, written together;
//! the head's summary per batch; what a head and a starling read; and the end of a piece.

use std::collections::HashMap;
use std::future::Future;

use serde::Serialize;
use serde_json::json;

use super::fit::{self, Order, Part};
use crate::board::{BoardPostView, BoardStore, PieceRef};
use crate::db::{Sqlite, now_ms};
use crate::protocol::{self, Kind, Msg, Who};
use crate::specialties::{CustomSpecialty, NewCustom, insert_custom};
use crate::work::{Filing, NewTask, Task, insert_tasks};

/// How much of a board post's body a head reads, per entry.
const BOARD_CHARS: usize = 2000;
/// How many of the newest asks, deliveries and own asks a head reads, per list.
const BOARD_POSTS: usize = 20;
/// How many open pieces of its department a head sees.
const BOARD_OPEN: i64 = 20;
/// How much of an order's summary a finished piece keeps, per order.
const OUTCOME_CHARS: usize = 1200;

/// A work order as the board and the pipeline read it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct WorkOrderView {
    pub task_id: i64,
    pub code: String,
    pub piece_id: i64,
    pub batch: i64,
    pub position: i64,
    pub specialty: String,
    pub starlings: i64,
    pub formation: String,
    pub rounds: i64,
    pub model: String,
    pub effort: String,
    pub location: String,
    pub unrestricted: bool,
    pub songs: Vec<String>,
    pub files: Vec<String>,
    pub why: String,
    pub delivers: String,
    pub delivery: String,
    pub note: String,
    /// The name of the head who wrote it.
    pub head: String,
    /// What the order is judged against: its done_when as it was written.
    pub bar: String,
    pub parts: Vec<Part>,
    /// One model per starling; the first is `model`.
    pub models: Vec<String>,
    pub positions: Vec<String>,
    pub legs: Vec<String>,
    /// Where the order stands in its formation; empty before it starts.
    pub phase: String,
    pub start_sha: String,
    pub ruling: String,
    pub dissent: String,
    pub kept_slot: Option<i64>,
    /// accept or drop at the round cap, empty until then.
    pub verdict: String,
    pub verdict_note: String,
    /// The part a restricted model refused while the owner chooses what to do with it, as JSON (see
    /// `formation::refusal`); empty when none waits.
    #[serde(skip)]
    pub refusal: String,
}

/// A JSON list column; one the code cannot read is empty.
fn list<T: serde::de::DeserializeOwned>(json: &str) -> Vec<T> {
    serde_json::from_str(json).unwrap_or_default()
}

fn to_list<T: Serialize>(items: &[T]) -> String {
    serde_json::to_string(items).unwrap_or_else(|_| "[]".into())
}

#[derive(sqlx::FromRow)]
struct Row {
    task_id: i64,
    piece_id: i64,
    batch: i64,
    position: i64,
    specialty: String,
    starlings: i64,
    formation: String,
    rounds: i64,
    model: String,
    effort: String,
    location: String,
    unrestricted: bool,
    songs: String,
    files: String,
    why: String,
    delivers: String,
    delivery: String,
    note: String,
    head: String,
    bar: String,
    parts: String,
    models: String,
    positions: String,
    legs: String,
    phase: String,
    start_sha: String,
    ruling: String,
    dissent: String,
    kept_slot: Option<i64>,
    verdict: String,
    verdict_note: String,
    refusal: String,
}

impl From<Row> for WorkOrderView {
    fn from(r: Row) -> Self {
        Self {
            task_id: r.task_id,
            code: fit::code(r.piece_id, r.position),
            piece_id: r.piece_id,
            batch: r.batch,
            position: r.position,
            specialty: r.specialty,
            starlings: r.starlings,
            formation: r.formation,
            rounds: r.rounds,
            model: r.model,
            effort: r.effort,
            location: r.location,
            unrestricted: r.unrestricted,
            songs: r.songs.split_whitespace().map(str::to_owned).collect(),
            files: r
                .files
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect(),
            why: r.why,
            delivers: r.delivers,
            delivery: r.delivery,
            note: r.note,
            head: r.head,
            bar: r.bar,
            parts: list(&r.parts),
            models: list(&r.models),
            positions: list(&r.positions),
            legs: list(&r.legs),
            phase: r.phase,
            start_sha: r.start_sha,
            ruling: r.ruling,
            dissent: r.dissent,
            kept_slot: r.kept_slot,
            verdict: r.verdict,
            verdict_note: r.verdict_note,
            refusal: r.refusal,
        }
    }
}

/// The columns of [`Row`], with the head's name from the order's department.
macro_rules! select_order {
    () => {
        "SELECT w.task_id, w.piece_id, w.batch, w.position, w.specialty, w.starlings, w.formation,
       w.rounds, w.model, w.effort, w.location, w.unrestricted, w.songs, w.files, w.why, w.delivers, w.delivery,
       w.note, coalesce((SELECT d.head FROM departments d WHERE d.key = t.department
                          AND (d.project_id IS NULL OR d.project_id = t.project_id) LIMIT 1), '') AS head,
       w.bar, w.parts, w.models, w.positions, w.legs, w.phase, w.start_sha, w.ruling, w.dissent, w.kept_slot,
       w.verdict, w.verdict_note, w.refusal
     FROM work_orders w JOIN tasks t ON t.id = w.task_id"
    };
}

/// The request a piece was filed for and who planned it, as the audit shows it.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct AuditRequest {
    pub number: i64,
    /// Who planned it when its planner could not (`trina` or `rumbo`); empty when nobody stood in.
    pub fallback: String,
    pub fallback_model: String,
    pub fallback_reason: String,
}

/// One order of the audited batch, without its seats and runs.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct AuditOrder {
    pub task_id: i64,
    pub title: String,
    pub formation: String,
    pub unrestricted: bool,
    pub state: String,
}

/// The latest judgment of whether an order breaks a veto of work.
#[derive(Debug, Clone, Serialize)]
pub struct AuditVeto {
    #[serde(skip)]
    pub task_id: i64,
    /// `clear`, `vetoed` or `unjudged`.
    pub verdict: String,
    /// The veto values it broke.
    pub broken: Vec<String>,
    pub reason: String,
    pub model: String,
}

/// One run of an order, or of its piece's head.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct AuditRun {
    #[serde(skip)]
    pub task_id: i64,
    pub role: String,
    /// The seat the run worked in; None for the order's own calls.
    pub member: Option<i64>,
    pub model: String,
    pub effort: String,
    pub outcome: String,
    pub rerouted_from: String,
    pub escalated_from: String,
    pub started_at: i64,
}

/// The orders an audit of this task covers (`?1`): the task itself when it is an order, else the orders of its latest
/// batch and, of a piece planned again, the ones done before. A literal, for `concat!`.
macro_rules! audited_orders {
    () => {
        "SELECT w.task_id FROM work_orders w
         WHERE w.task_id = ?1
            OR (w.piece_id = ?1 AND w.batch = (SELECT max(batch) FROM work_orders WHERE piece_id = ?1))
            OR (w.piece_id = ?1 AND EXISTS (SELECT 1 FROM task_events e WHERE e.task_id = ?1 AND e.kind = 'replanned')
                AND EXISTS (SELECT 1 FROM tasks d WHERE d.id = w.task_id AND d.state = 'done'))"
    };
}

/// The columns of [`AuditRun`] (a literal, for `concat!`).
macro_rules! audit_run_columns {
    () => {
        "r.task_id, r.role, r.member, r.model, r.effort, r.outcome, r.rerouted_from, r.escalated_from, r.started_at"
    };
}

/// What a head reads on its department board: the posts that concern its piece, one entry each, and the department's
/// other open pieces.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeadBoard {
    /// Asks other departments made of this piece.
    pub asks: Vec<String>,
    /// Deliveries addressed to this piece.
    pub delivery: Vec<String>,
    /// The asks this piece made, each with whether a delivery replied to it.
    pub asked: Vec<String>,
    /// The department's other open pieces in the project.
    pub open: Vec<String>,
}

/// Which side of a post the reading piece is on: what others posted to it comes «From» their department, its own asks
/// go «To» the department asked.
#[derive(Clone, Copy)]
enum Side {
    From,
    To,
}

/// The id of a piece a post names.
fn piece_of(piece: &Option<PieceRef>) -> Option<i64> {
    piece.as_ref().map(|p| p.id)
}

/// A department as a head reads it: «Name (Head)», the name alone without a head, the key when it has no name.
fn department_label(key: &str, name: &str, head: &str) -> String {
    match (name.trim(), head.trim()) {
        ("", _) => key.to_owned(),
        (name, "") => name.to_owned(),
        (name, head) => format!("{name} ({head})"),
    }
}

/// One post as a head reads it: a one-line header the code writes (`From` or `To` the other department, the kind and
/// the title), the body, and for an ask what it is done when and, when it is the reader's own, whether a delivery
/// replied to it.
fn post_entry(post: &BoardPostView, side: Side, state: Option<&str>) -> String {
    let (word, who) = match side {
        Side::From => (
            "From",
            department_label(&post.from_department, &post.from_name, &post.from_head),
        ),
        Side::To => (
            "To",
            department_label(&post.to_department, &post.to_name, &post.to_head),
        ),
    };
    let title = fit::clip(&fit::one_line(&post.title), fit::TITLE_CHARS);
    let mut entry = format!(
        "{word} {}, {}: {title}\n\n{}",
        fit::one_line(&who),
        post.kind,
        fit::clip(&post.body, BOARD_CHARS)
    );
    let done_when = fit::clip(&post.done_when, fit::DONE_CHARS);
    if post.kind == "ask" && !done_when.is_empty() {
        entry.push_str(&format!("\n\nDone when: {done_when}"));
    }
    if let Some(state) = state {
        entry.push_str(&format!("\n\n{state}"));
    }
    entry
}

/// Keep only the newest `max` entries of a list in id order.
fn newest(list: &mut Vec<String>, max: usize) {
    let extra = list.len().saturating_sub(max);
    list.drain(..extra);
}

/// The work orders a head wrote, to store.
pub struct NewOrders<'a> {
    pub piece_id: i64,
    pub department: &'a str,
    pub summary: &'a str,
    pub settled: &'a [String],
    pub plan_text: &'a str,
    pub orders: &'a [Order],
    /// The specialties the head made for this piece; the orders name them.
    pub specialties: &'a [fit::MadeToMeasure],
}

/// Create the specialties a head made, as temporary ones of the piece in its project and the department it is
/// filed to, inside the transaction that saves the orders. Keyed by lowercase name, the way fit matched them; the
/// department's kept song specialties come first, so an order naming one carries the existing row and none is made.
async fn save_specialties(
    tx: &mut sqlx::SqliteConnection,
    piece: &Task,
    department: &str,
    specialties: &[fit::MadeToMeasure],
) -> Result<HashMap<String, CustomSpecialty>, sqlx::Error> {
    let mut made = HashMap::new();
    // The project's own department of that key first, else the house one; none fails the whole save.
    // A subquery always gives one row: NULL when there is no such department.
    let department_id: Option<i64> = sqlx::query_scalar(concat!(
        "SELECT ",
        crate::departments::project_department!("?1", "?2")
    ))
    .bind(department)
    .bind(piece.project_id)
    .fetch_one(&mut *tx)
    .await?;
    let Some(department_id) = department_id else {
        return if specialties.is_empty() {
            Ok(made)
        } else {
            Err(sqlx::Error::RowNotFound)
        };
    };
    for kept in crate::specialties::kept_songs_of(tx, piece.project_id, department_id).await? {
        made.insert(kept.name.to_lowercase(), kept);
    }
    for s in specialties {
        let new = NewCustom {
            project_id: piece.project_id,
            department_id,
            task_id: piece.id,
            name: s.name.clone(),
            kind: s.kind,
            description: s.what.clone(),
            songs: s.songs.clone(),
        };
        made.insert(s.name.to_lowercase(), insert_custom(tx, &new).await?);
    }
    Ok(made)
}

/// The asks a head made of other departments, to store.
pub struct NewAsks<'a> {
    pub piece_id: i64,
    pub department: &'a str,
    pub summary: &'a str,
    pub settled: &'a [String],
    pub asks: &'a [fit::Ask],
    /// Manual mode: the asked pieces are filed as proposals the owner approves.
    pub manual: bool,
}

/// Where a piece stands in the asks: the departments up the chain of asks that created it, nearest first, and how
/// many times its own head has asked already.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AskTrail {
    pub chain: Vec<String>,
    pub rounds: i64,
}

/// How far up the chain of asks [`OrderStore::ask_trail`] looks: one step past the deepest chain a head may ask from.
const CHAIN_STEPS: usize = fit::MAX_ASK_DEPTH + 1;

/// See [`OrderStore::last_position`].
async fn last_position(
    conn: &mut sqlx::SqliteConnection,
    piece_id: i64,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT coalesce(max(position), 0) FROM work_orders WHERE piece_id = ?")
        .bind(piece_id)
        .fetch_one(conn)
        .await
}

/// How many times a piece goes back to its head because an order of it was dropped.
pub const MAX_REPLANS: i64 = 2;

/// The task event of a piece stopped for what it had cost.
pub const OVERSPENT: &str = "overspent";

/// An order of a piece as its head reads it when the piece is planned again.
#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct EarlierOrder {
    pub task_id: i64,
    pub piece_id: i64,
    pub batch: i64,
    pub position: i64,
    pub title: String,
    pub what: String,
    pub done_when: String,
    pub state: String,
    pub stage: String,
    pub outcome: String,
}

impl EarlierOrder {
    /// `W-<piece>.<position>`.
    pub fn code(&self) -> String {
        fit::code(self.piece_id, self.position)
    }

    pub fn done(&self) -> bool {
        self.state == "done"
    }

    pub fn dropped(&self) -> bool {
        self.state == "cancelled" && self.stage == "dropped"
    }

    /// It never started: it was taken back when its piece was planned again.
    pub fn taken_back(&self) -> bool {
        self.state == "cancelled" && self.stage == "replanned"
    }
}

/// See [`OrderStore::orders_so_far`].
async fn so_far(
    conn: &mut sqlx::SqliteConnection,
    piece_id: i64,
) -> Result<Vec<EarlierOrder>, sqlx::Error> {
    let mut all: Vec<EarlierOrder> = sqlx::query_as(
        "SELECT w.task_id, w.piece_id, w.batch, w.position, t.title, t.objective AS what, t.done_when, t.state,
                t.stage, t.outcome
         FROM work_orders w JOIN tasks t ON t.id = w.task_id WHERE w.piece_id = ? ORDER BY w.batch, w.position",
    )
    .bind(piece_id)
    .fetch_all(conn)
    .await?;
    let mut from = all.last().map_or(0, |o| o.batch);
    while let Some(before) = all.iter().map(|o| o.batch).filter(|b| *b < from).max() {
        if !all.iter().any(|o| o.batch == before && o.dropped()) {
            break;
        }
        from = before;
    }
    all.retain(|o| o.batch >= from);
    Ok(all)
}

/// The next batch of a piece: one more than the highest of its orders and of its head's summaries, so a batch of
/// asks (a summary without orders) and a batch of orders never share a number.
async fn next_batch(conn: &mut sqlx::SqliteConnection, piece_id: i64) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT max(coalesce((SELECT max(batch) FROM work_orders WHERE piece_id = ?1), 0),
                    coalesce((SELECT max(batch) FROM head_plans WHERE piece_id = ?1), 0)) + 1",
    )
    .bind(piece_id)
    .fetch_one(conn)
    .await
}

/// What [`OrderStore::cascade`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cascaded {
    /// The work orders that were working (the piece's own and those of the asked pieces cancelled), so their agents
    /// can be stopped. Empty on a resume.
    pub working: Vec<i64>,
    /// The asked pieces cancelled with the piece, at every depth.
    pub asked: Vec<i64>,
}

/// The states a piece's open orders leave when the piece is paused, resumed (`todo`) or cancelled; None for any
/// other state, which they do not follow.
fn followed_from(state: &str) -> Option<&'static [&'static str]> {
    match state {
        "paused" => Some(&["todo", "working", "blocked"]),
        "todo" => Some(&["paused"]),
        "cancelled" => Some(&["todo", "working", "blocked", "paused", "waiting_user"]),
        _ => None,
    }
}

/// A piece's open orders follow it to `state` (paused, todo or cancelled; any other state moves nothing). Returns
/// those that were working, so their agents can be stopped. Call it inside the transaction that moves the piece.
pub(crate) async fn orders_follow(
    conn: &mut sqlx::SqliteConnection,
    piece_id: i64,
    state: &str,
    now: i64,
) -> Result<Vec<i64>, sqlx::Error> {
    let Some(from) = followed_from(state) else {
        return Ok(Vec::new());
    };
    let working: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM tasks WHERE parent_id = ? AND state = 'working' ORDER BY id",
    )
    .bind(piece_id)
    .fetch_all(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE tasks SET state = ?2, updated_at = ?3, state_changed_at = ?3,
           blocked_by_decision = CASE WHEN ?2 = 'cancelled' THEN NULL ELSE blocked_by_decision END
         WHERE parent_id = ?1 AND state IN (SELECT value FROM json_each(?4))",
    )
    .bind(piece_id)
    .bind(state)
    .bind(now)
    .bind(serde_json::to_string(from).unwrap_or_else(|_| "[]".into()))
    .execute(&mut *conn)
    .await?;
    Ok(working)
}

/// What an asked piece is to do: the ask, what it delivers, and who asked it for which piece.
fn asked_objective(ask: &fit::Ask, asker: &str, piece_title: &str) -> String {
    let delivers = if ask.delivers == "report" {
        "It delivers a report: a text the asking head builds on."
    } else {
        "It delivers a change to the project."
    };
    format!(
        "{}\n\n{delivers}\nAsked by {asker} for its piece «{}».",
        ask.what.trim(),
        fit::clip(&fit::one_line(piece_title), fit::TITLE_CHARS)
    )
}

pub trait OrderStore: Clone + Send + Sync + 'static {
    /// Every call that worked for a task (a piece or an order; a piece takes its orders' too), oldest first.
    fn task_dossier(
        &self,
        project: i64,
        task_id: i64,
    ) -> impl Future<Output = Result<Vec<super::DossierRow>, sqlx::Error>> + Send;
    /// Every call that worked for a request (its direction and its pieces' with their orders), oldest first.
    fn request_dossier(
        &self,
        project: i64,
        request_id: i64,
    ) -> impl Future<Output = Result<Vec<super::DossierRow>, sqlx::Error>> + Send;
    /// Store a head's asks in one transaction: per ask a new piece of the asked department (filed by the head, for
    /// the same request; a proposal in manual mode), its ask post and the asker's dependency on it; the head's
    /// summary as a batch without orders; the asker waiting at stage `asked` and an `asked` event. None, and nothing
    /// stored, unless the piece is still working. Returns the new pieces' ids.
    fn save_asks(
        &self,
        new: NewAsks<'_>,
        now: i64,
    ) -> impl Future<Output = Result<Option<Vec<i64>>, sqlx::Error>> + Send;
    /// The chain of asks above a piece (at most [`CHAIN_STEPS`] departments) and how many rounds of asks its head
    /// made.
    fn ask_trail(
        &self,
        piece_id: i64,
    ) -> impl Future<Output = Result<AskTrail, sqlx::Error>> + Send;
    /// Store a head's orders in one transaction: one child task and one `work_orders` row each, their dependencies,
    /// the head's summary, and the piece waiting at stage `ordered` with its plan. None, and nothing stored, unless
    /// the piece is still working (the owner may have moved it while its head wrote). Returns the orders' task ids.
    fn save_orders(
        &self,
        new: NewOrders<'_>,
    ) -> impl Future<Output = Result<Option<Vec<i64>>, sqlx::Error>> + Send;
    fn work_order(
        &self,
        task_id: i64,
    ) -> impl Future<Output = Result<Option<WorkOrderView>, sqlx::Error>> + Send;
    /// Every work order of the project, by task id, in one query.
    fn orders_of_project(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<HashMap<i64, WorkOrderView>, sqlx::Error>> + Send;
    /// What the earlier orders an order waits for gave: (code, title, delivery or else outcome), by position.
    fn order_inputs(
        &self,
        task_id: i64,
    ) -> impl Future<Output = Result<Vec<(String, String, String)>, sqlx::Error>> + Send;
    fn head_board(
        &self,
        piece_id: i64,
        department: &str,
    ) -> impl Future<Output = Result<HeadBoard, sqlx::Error>> + Send;
    /// The newest orders of the department in the project that Cifra warned about, newest first, at most `limit`:
    /// (order code, the warning as its event keeps it). `fallback` is the department of a task that names none.
    fn context_warnings(
        &self,
        project: i64,
        department: &str,
        fallback: &str,
        limit: i64,
    ) -> impl Future<Output = Result<Vec<(String, String)>, sqlx::Error>> + Send;
    fn set_delivery(
        &self,
        task_id: i64,
        text: &str,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// The highest position among all the orders the piece ever had; 0 with none.
    fn last_position(&self, piece_id: i64)
    -> impl Future<Output = Result<i64, sqlx::Error>> + Send;
    /// The orders that make up a piece's work so far: its latest batch and, before it, each batch that ended in a
    /// dropped order, since the next one goes on from it.
    fn orders_so_far(
        &self,
        piece_id: i64,
    ) -> impl Future<Output = Result<Vec<EarlierOrder>, sqlx::Error>> + Send;
    /// The work of order `dropped` was dropped with `why`: in one transaction, it ends cancelled, the orders of its
    /// piece that never started are taken back, and the piece goes back to its head, who plans what is missing. None,
    /// and nothing changed, when the piece goes on without that order: the owner chose to leave it out, the piece was
    /// planned again [`MAX_REPLANS`] times already, it no longer waits on its orders or another one is under way.
    fn replan_piece(
        &self,
        dropped: i64,
        why: &str,
    ) -> impl Future<Output = Result<Option<Task>, sqlx::Error>> + Send;
    /// Stop a piece that has cost more than `times` its `forecast` and still has orders to start: in one transaction,
    /// they are taken back and the piece goes back to its head. None, and nothing changed, when it has not, one of its
    /// orders is under way, or it was stopped for this before.
    fn stop_overspent(
        &self,
        piece_id: i64,
        forecast: f64,
        times: f64,
    ) -> impl Future<Output = Result<Option<Task>, sqlx::Error>> + Send;
    /// End a piece whose latest batch of orders is all done or cancelled, in one transaction: done when at least one
    /// is done (its outcome one line per done order, then one per order left out), else cancelled. Returns it with its
    /// branch; None when it is not waiting on orders or some are still open.
    fn finish_piece(
        &self,
        piece_id: i64,
        touches: Option<&str>,
    ) -> impl Future<Output = Result<Option<(Task, String)>, sqlx::Error>> + Send;
    /// The owner paused (`paused`), resumed (`todo`) or cancelled (`cancelled`) a piece: its open orders follow, and
    /// a cancelled piece takes with it the open pieces it asked for (see [`crate::board::cancel_asked`]).
    fn cascade(
        &self,
        piece_id: i64,
        state: &str,
    ) -> impl Future<Output = Result<Cascaded, sqlx::Error>> + Send;
    /// The request the task was filed for, when it has one.
    fn audit_request(
        &self,
        task_id: i64,
    ) -> impl Future<Output = Result<Option<AuditRequest>, sqlx::Error>> + Send;
    /// The orders an audit of the task covers, in order: the task itself when it is an order, else the orders of the
    /// piece's latest batch.
    fn audit_orders(
        &self,
        task_id: i64,
    ) -> impl Future<Output = Result<Vec<AuditOrder>, sqlx::Error>> + Send;
    /// The latest veto check of each order the audit covers.
    fn audit_vetoes(
        &self,
        task_id: i64,
    ) -> impl Future<Output = Result<Vec<AuditVeto>, sqlx::Error>> + Send;
    /// Every run of the orders the audit covers, oldest first.
    fn audit_runs(
        &self,
        task_id: i64,
    ) -> impl Future<Output = Result<Vec<AuditRun>, sqlx::Error>> + Send;
    /// The head's own runs on a piece (ordering, review) and Vigía's, oldest first; none for an order, whose runs
    /// are its own.
    fn audit_head_runs(
        &self,
        piece_id: i64,
    ) -> impl Future<Output = Result<Vec<AuditRun>, sqlx::Error>> + Send;
    /// The latest head summary of each piece of a plan, by piece id.
    fn head_summaries(
        &self,
        plan_id: i64,
    ) -> impl Future<Output = Result<HashMap<i64, String>, sqlx::Error>> + Send;
    /// What the head of a piece needs from the request it was filed for; `None` for a piece with no request.
    fn piece_request(
        &self,
        piece_id: i64,
    ) -> impl Future<Output = Result<Option<PieceRequest>, sqlx::Error>> + Send;
    /// The language of the request the piece was filed for, when it has one.
    fn piece_language(
        &self,
        piece_id: i64,
    ) -> impl Future<Output = Result<Option<String>, sqlx::Error>> + Send {
        async move { Ok(self.piece_request(piece_id).await?.and_then(|r| r.language)) }
    }
}

/// The request a piece was filed for, as its head reads it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PieceRequest {
    /// Its language, when it has one.
    pub language: Option<String>,
    /// The model that coordinates it in Rumbo's place, when it has a fallback.
    pub fallback_model: Option<String>,
}

impl OrderStore for Sqlite {
    async fn task_dossier(
        &self,
        project: i64,
        task_id: i64,
    ) -> Result<Vec<super::DossierRow>, sqlx::Error> {
        self.dossier_rows(project, Some(task_id), None).await
    }

    async fn request_dossier(
        &self,
        project: i64,
        request_id: i64,
    ) -> Result<Vec<super::DossierRow>, sqlx::Error> {
        self.dossier_rows(project, None, Some(request_id)).await
    }

    async fn save_asks(&self, new: NewAsks<'_>, now: i64) -> Result<Option<Vec<i64>>, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let piece: Option<Task> =
            sqlx::query_as("SELECT * FROM tasks WHERE id = ? AND state = 'working'")
                .bind(new.piece_id)
                .fetch_optional(&mut *tx)
                .await?;
        let Some(piece) = piece else {
            return Ok(None);
        };
        let (name, head): (String, String) = sqlx::query_as(concat!(
            "SELECT ",
            crate::board::store::department_field!("?2", "name"),
            ", ",
            crate::board::store::department_field!("?2", "head"),
            " FROM tasks p WHERE p.id = ?1"
        ))
        .bind(piece.id)
        .bind(new.department)
        .fetch_one(&mut *tx)
        .await?;
        let asker = department_label(new.department, &name, &head);
        let batch = next_batch(&mut tx, piece.id).await?;
        let filing = Filing {
            project: piece.project_id,
            owner_words: "",
            manual: new.manual,
            created_by: "head",
            request_id: piece.request_id,
            now,
        };
        let mut ids: Vec<i64> = Vec::new();
        for ask in new.asks {
            let task = NewTask {
                title: ask.title.clone(),
                objective: asked_objective(ask, &asker, &piece.title),
                done_when: ask.done_when.clone(),
                size: "normal".into(),
                department: ask.to.clone(),
                after_tasks: Vec::new(),
                after_new: Vec::new(),
                ..NewTask::default()
            };
            // One at a time, so each id stays with its ask.
            let Some(&id) = insert_tasks(&mut tx, &filing, std::slice::from_ref(&task))
                .await?
                .first()
            else {
                continue;
            };
            crate::board::insert_post(
                &mut tx,
                &crate::board::NewPost {
                    project_id: piece.project_id,
                    request_id: piece.request_id,
                    kind: "ask",
                    from_department: new.department,
                    to_department: &ask.to,
                    from_piece: Some(piece.id),
                    for_piece: Some(id),
                    reply_to: None,
                    title: &ask.title,
                    body: &ask.what,
                    done_when: &ask.done_when,
                    created_at: now,
                },
            )
            .await?;
            sqlx::query(
                "INSERT OR IGNORE INTO task_dependencies(task_id, depends_on) VALUES (?, ?)",
            )
            .bind(piece.id)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            ids.push(id);
        }
        sqlx::query(
            "INSERT INTO head_plans(piece_id, batch, department, summary, settled, created_at) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(piece.id)
        .bind(batch)
        .bind(new.department)
        .bind(new.summary)
        .bind(new.settled.join("\n"))
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE tasks SET state = 'todo', stage = 'asked', department = ?2, updated_at = ?3, state_changed_at = ?3
             WHERE id = ?1",
        )
        .bind(piece.id)
        .bind(new.department)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        let mut asked: Vec<&str> = Vec::new();
        for ask in new.asks {
            if !asked.contains(&ask.to.as_str()) {
                asked.push(&ask.to);
            }
        }
        sqlx::query(
            "INSERT INTO task_events(task_id, kind, note, created_at) VALUES (?, 'asked', ?, ?)",
        )
        .bind(piece.id)
        .bind(format!("asked {}", asked.join(", ")))
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(ids))
    }

    async fn ask_trail(&self, piece_id: i64) -> Result<AskTrail, sqlx::Error> {
        let mut trail = AskTrail::default();
        let mut piece = piece_id;
        for _ in 0..CHAIN_STEPS {
            let up: Option<(Option<i64>, String)> = sqlx::query_as(
                "SELECT from_piece, from_department FROM board_posts
                 WHERE kind = 'ask' AND for_piece = ? ORDER BY id DESC LIMIT 1",
            )
            .bind(piece)
            .fetch_optional(&self.pool)
            .await?;
            let Some((from, department)) = up else {
                break;
            };
            trail.chain.push(department);
            match from {
                Some(from) if from != piece => piece = from,
                _ => break,
            }
        }
        // A summary with no orders in its batch is a round of asks.
        trail.rounds = sqlx::query_scalar(
            "SELECT count(*) FROM head_plans h WHERE h.piece_id = ?
               AND NOT EXISTS (SELECT 1 FROM work_orders w WHERE w.piece_id = h.piece_id AND w.batch = h.batch)",
        )
        .bind(piece_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(trail)
    }

    async fn piece_request(&self, piece_id: i64) -> Result<Option<PieceRequest>, sqlx::Error> {
        let row: Option<(String, String, String)> = sqlx::query_as(
            "SELECT r.language, r.fallback, r.fallback_model FROM requests r JOIN tasks t ON t.request_id = r.id
             WHERE t.id = ?",
        )
        .bind(piece_id)
        .fetch_optional(&self.pool)
        .await?;
        let filled = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
        Ok(row.map(|(language, fallback, model)| PieceRequest {
            language: filled(&language),
            fallback_model: filled(&fallback).and(filled(&model)),
        }))
    }

    async fn save_orders(&self, new: NewOrders<'_>) -> Result<Option<Vec<i64>>, sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let piece: Option<Task> =
            sqlx::query_as("SELECT * FROM tasks WHERE id = ? AND state = 'working'")
                .bind(new.piece_id)
                .fetch_optional(&mut *tx)
                .await?;
        let Some(piece) = piece else {
            return Ok(None);
        };
        let batch = next_batch(&mut tx, piece.id).await?;
        let base = last_position(&mut tx, piece.id).await?;
        let made = save_specialties(&mut tx, &piece, new.department, new.specialties).await?;
        let mut ids: Vec<i64> = Vec::new();
        for o in new.orders {
            // fit names only specialties of the same answer; a name missing here is a caller's bug, and the whole
            // save fails rather than store an order without its specialty.
            let named = |name: &String| {
                made.get(&name.to_lowercase()).ok_or_else(|| {
                    sqlx::Error::Protocol(format!(
                        "an order names an unknown new specialty «{name}»"
                    ))
                })
            };
            let specialty = match &o.made_specialty {
                Some(name) => named(name)?.key.as_str(),
                None => o.specialty.as_str(),
            };
            let custom_songs = o
                .made_songs
                .iter()
                .map(|name| named(name).map(|c| c.id))
                .collect::<Result<Vec<i64>, _>>()?;
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO tasks(project_id, parent_id, title, objective, done_when, request, size, department,
                                   created_by, stage, created_at, updated_at, state_changed_at, request_id)
                 VALUES (?, ?, ?, ?, ?, '', ?, ?, 'head', 'queued', ?, ?, ?, ?) RETURNING id",
            )
            .bind(piece.project_id)
            .bind(piece.id)
            .bind(&o.title)
            .bind(&o.what)
            .bind(&o.done_when)
            .bind(&o.size)
            .bind(new.department)
            .bind(now)
            .bind(now)
            .bind(now)
            .bind(piece.request_id)
            .fetch_one(&mut *tx)
            .await?;
            for before in &o.after {
                let Some(dep) = usize::try_from(*before - 1).ok().and_then(|i| ids.get(i)) else {
                    continue;
                };
                sqlx::query(
                    "INSERT OR IGNORE INTO task_dependencies(task_id, depends_on) VALUES (?, ?)",
                )
                .bind(id)
                .bind(dep)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query(
                "INSERT INTO work_orders(task_id, piece_id, batch, position, specialty, starlings, formation, rounds,
                                         model, effort, location, unrestricted, songs, files, why, delivers, note,
                                         created_at, bar, parts, models, positions, legs, custom_songs)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(id)
            .bind(piece.id)
            .bind(batch)
            .bind(base + o.position)
            .bind(specialty)
            .bind(o.starlings)
            .bind(&o.formation)
            .bind(o.rounds)
            .bind(&o.model)
            .bind(&o.effort)
            .bind(&o.location)
            .bind(o.unrestricted)
            .bind(o.songs.join(" "))
            .bind(o.files.join("\n"))
            .bind(&o.why)
            .bind(&o.delivers)
            .bind(&o.note)
            .bind(now)
            .bind(&o.bar)
            .bind(to_list(&o.parts))
            .bind(to_list(&o.models))
            .bind(to_list(&o.positions))
            .bind(to_list(&o.legs))
            .bind(to_list(&custom_songs))
            .execute(&mut *tx)
            .await?;
            let order = Msg::new(
                piece.project_id,
                Kind::Assignment,
                Who::Head(new.department.to_owned()),
                Who::Starling(id),
                json!({"model": o.model, "effort": o.effort, "songs": o.songs.len(), "max_rounds": o.rounds}),
            )
            .task(id)
            .request(piece.request_id)
            .saying(&o.what);
            protocol::put(&mut tx, &order).await?;
            ids.push(id);
        }
        sqlx::query(
            "INSERT INTO head_plans(piece_id, batch, department, summary, settled, created_at) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(piece.id)
        .bind(batch)
        .bind(new.department)
        .bind(new.summary)
        .bind(new.settled.join("\n"))
        .bind(now)
        .execute(&mut *tx)
        .await?;
        // What the owner asked of the piece (a comment on an earlier delivery) is now in the head's orders.
        sqlx::query("UPDATE findings SET state = 'fixed' WHERE task_id = ? AND state = 'open'")
            .bind(piece.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE tasks SET plan = ?2, state = 'todo', stage = 'ordered', department = ?3, updated_at = ?4,
               state_changed_at = ?4
             WHERE id = ?1",
        )
        .bind(piece.id)
        .bind(new.plan_text)
        .bind(new.department)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(ids))
    }

    async fn work_order(&self, task_id: i64) -> Result<Option<WorkOrderView>, sqlx::Error> {
        let row: Option<Row> = sqlx::query_as(concat!(select_order!(), " WHERE w.task_id = ?"))
            .bind(task_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(WorkOrderView::from))
    }

    async fn orders_of_project(
        &self,
        project: i64,
    ) -> Result<HashMap<i64, WorkOrderView>, sqlx::Error> {
        let rows: Vec<Row> = sqlx::query_as(concat!(
            select_order!(),
            " WHERE t.project_id = ? ORDER BY w.task_id"
        ))
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (r.task_id, WorkOrderView::from(r)))
            .collect())
    }

    async fn order_inputs(
        &self,
        task_id: i64,
    ) -> Result<Vec<(String, String, String)>, sqlx::Error> {
        let rows: Vec<(i64, i64, String, String)> = sqlx::query_as(
            "SELECT w.piece_id, w.position, t.title, CASE WHEN w.delivery <> '' THEN w.delivery ELSE t.outcome END
             FROM task_dependencies d JOIN work_orders w ON w.task_id = d.depends_on JOIN tasks t ON t.id = w.task_id
             WHERE d.task_id = ? ORDER BY w.position",
        )
        .bind(task_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(piece, position, title, text)| (fit::code(piece, position), title, text))
            .collect())
    }

    async fn context_warnings(
        &self,
        project: i64,
        department: &str,
        fallback: &str,
        limit: i64,
    ) -> Result<Vec<(String, String)>, sqlx::Error> {
        sqlx::query_as(concat!(
            "SELECT 'W-' || w.piece_id || '.' || w.position, e.note
             FROM task_events e
             JOIN tasks t ON t.id = e.task_id
             JOIN work_orders w ON w.task_id = t.id
             JOIN tasks p ON p.id = w.piece_id
             WHERE e.kind = ?4 AND t.project_id = ?1 AND ",
            super::run_department!("?3"),
            " = ?2
             ORDER BY e.id DESC LIMIT ?5"
        ))
        .bind(project)
        .bind(department)
        .bind(fallback)
        .bind(super::warning::KIND)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
    }

    async fn head_board(&self, piece_id: i64, department: &str) -> Result<HeadBoard, sqlx::Error> {
        let mut board = HeadBoard::default();
        let posts = self.posts_for_piece(piece_id).await?;
        let answered: Vec<i64> = posts
            .iter()
            .filter(|p| p.kind == "delivery" && piece_of(&p.for_piece) == Some(piece_id))
            .filter_map(|p| p.reply_to)
            .collect();
        for post in &posts {
            if piece_of(&post.from_piece) == Some(piece_id) {
                let state = if answered.contains(&post.id) {
                    "A delivery replied to this ask."
                } else {
                    "No delivery has replied to this ask yet."
                };
                board.asked.push(post_entry(post, Side::To, Some(state)));
            } else if post.kind == "ask" {
                board.asks.push(post_entry(post, Side::From, None));
            } else {
                board.delivery.push(post_entry(post, Side::From, None));
            }
        }
        for list in [&mut board.asks, &mut board.delivery, &mut board.asked] {
            newest(list, BOARD_POSTS);
        }
        let open: Vec<(String, String)> = sqlx::query_as(
            "SELECT p.title, p.state FROM tasks p JOIN tasks me ON me.id = ?1
             WHERE p.project_id = me.project_id AND p.parent_id IS NULL AND p.id <> ?1 AND p.department = ?2
               AND p.state NOT IN ('done', 'cancelled')
             ORDER BY p.id LIMIT ?3",
        )
        .bind(piece_id)
        .bind(department)
        .bind(BOARD_OPEN)
        .fetch_all(&self.pool)
        .await?;
        board.open = open
            .into_iter()
            .map(|(title, state)| format!("{title} ({state})"))
            .collect();
        Ok(board)
    }

    async fn set_delivery(&self, task_id: i64, text: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE work_orders SET delivery = ? WHERE task_id = ?")
            .bind(text)
            .bind(task_id)
            .execute(&self.pool)
            .await
            .map(|_| ())
    }

    async fn last_position(&self, piece_id: i64) -> Result<i64, sqlx::Error> {
        let mut conn = self.pool.acquire().await?;
        last_position(&mut conn, piece_id).await
    }

    async fn orders_so_far(&self, piece_id: i64) -> Result<Vec<EarlierOrder>, sqlx::Error> {
        let mut conn = self.pool.acquire().await?;
        so_far(&mut conn, piece_id).await
    }

    async fn replan_piece(&self, dropped: i64, why: &str) -> Result<Option<Task>, sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        // A part refused by a model, or a debate, that the owner chose to leave out is not planned again.
        let found: Option<(i64, i64)> = sqlx::query_as(
            "SELECT w.piece_id, w.position FROM work_orders w JOIN tasks p ON p.id = w.piece_id
             WHERE w.task_id = ?1 AND w.refusal = '' AND w.phase <> 'arbitrating'
               AND p.stage = 'ordered' AND p.state NOT IN ('done', 'cancelled')
               AND NOT EXISTS (SELECT 1 FROM tasks o WHERE o.parent_id = p.id AND o.id <> ?1 AND o.state = 'working')
               AND (SELECT count(*) FROM task_events e WHERE e.task_id = p.id AND e.kind = 'replanned') < ?2",
        )
        .bind(dropped)
        .bind(MAX_REPLANS)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((piece_id, position)) = found else {
            return Ok(None);
        };
        let code = fit::code(piece_id, position);
        for (sql, note) in [
            (
                "UPDATE tasks SET state = 'cancelled', stage = 'dropped', outcome = ?2, updated_at = ?3,
                   state_changed_at = ?3 WHERE id = ?1",
                why.to_owned(),
            ),
            (
                "UPDATE tasks SET state = 'cancelled', stage = 'replanned', outcome = ?2, paused_until = NULL,
                   pause_reason = '', blocked_by_decision = NULL, updated_at = ?3, state_changed_at = ?3
                 WHERE parent_id = (SELECT parent_id FROM tasks WHERE id = ?1) AND id <> ?1
                   AND state NOT IN ('done', 'cancelled')",
                format!("Planned again with its piece: {code} was dropped before it started"),
            ),
        ] {
            sqlx::query(sql)
                .bind(dropped)
                .bind(note)
                .bind(now)
                .execute(&mut *tx)
                .await?;
        }
        // A piece the owner paused stays paused, and goes to its head when it is resumed.
        let piece: Task = sqlx::query_as(
            "UPDATE tasks SET state = CASE WHEN state = 'paused' THEN state ELSE 'todo' END, stage = 'queued',
               review_round = 0, updated_at = ?2, state_changed_at = ?2
             WHERE id = ?1 RETURNING *",
        )
        .bind(piece_id)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO task_events(task_id, kind, note, created_at) VALUES (?, 'replanned', ?, ?)")
            .bind(piece_id)
            .bind(format!("{code} was dropped: its head plans what is missing. {why}"))
            .bind(now)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Some(piece))
    }

    async fn stop_overspent(
        &self,
        piece_id: i64,
        forecast: f64,
        times: f64,
    ) -> Result<Option<Task>, sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let spent: Option<f64> = sqlx::query_scalar(
            "SELECT (SELECT TOTAL(r.cost_usd) FROM runs r
                     WHERE r.task_id = p.id OR r.task_id IN (SELECT id FROM tasks WHERE parent_id = p.id))
             FROM tasks p
             WHERE p.id = ?1 AND p.stage = 'ordered' AND p.state NOT IN ('done', 'cancelled')
               AND EXISTS (SELECT 1 FROM tasks o WHERE o.parent_id = p.id AND o.state NOT IN ('done', 'cancelled'))
               AND NOT EXISTS (SELECT 1 FROM tasks o WHERE o.parent_id = p.id AND o.state = 'working')
               AND NOT EXISTS (SELECT 1 FROM task_events e WHERE e.task_id = p.id AND e.kind = ?2)",
        )
        .bind(piece_id)
        .bind(OVERSPENT)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(spent) = spent.filter(|s| *s > forecast * times) else {
            return Ok(None);
        };
        let note =
            format!("It has cost {spent:.2} dollars, estimated, and {forecast:.2} were expected");
        sqlx::query(
            "UPDATE tasks SET state = 'cancelled', stage = 'replanned', outcome = ?2, paused_until = NULL,
               pause_reason = '', blocked_by_decision = NULL, updated_at = ?3, state_changed_at = ?3
             WHERE parent_id = ?1 AND state NOT IN ('done', 'cancelled')",
        )
        .bind(piece_id)
        .bind("Planned again with its piece, which cost more than expected")
        .bind(now)
        .execute(&mut *tx)
        .await?;
        // A piece the owner paused stays paused, and goes to its head when it is resumed.
        let piece: Task = sqlx::query_as(
            "UPDATE tasks SET state = CASE WHEN state = 'paused' THEN state ELSE 'todo' END, stage = 'queued',
               review_round = 0, updated_at = ?2, state_changed_at = ?2
             WHERE id = ?1 RETURNING *",
        )
        .bind(piece_id)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        for kind in [OVERSPENT, "replanned"] {
            sqlx::query(
                "INSERT INTO task_events(task_id, kind, note, created_at) VALUES (?, ?, ?, ?)",
            )
            .bind(piece_id)
            .bind(kind)
            .bind(&note)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(Some(piece))
    }

    async fn finish_piece(
        &self,
        piece_id: i64,
        touches: Option<&str>,
    ) -> Result<Option<(Task, String)>, sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let waiting: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM tasks WHERE id = ? AND stage = 'ordered' AND state NOT IN ('done', 'cancelled')",
        )
        .bind(piece_id)
        .fetch_optional(&mut *tx)
        .await?;
        if waiting.is_none() {
            return Ok(None);
        }
        let orders = so_far(&mut tx, piece_id).await?;
        // None left (the owner deleted them) is as good as all cancelled: there is nothing more to wait for.
        if orders
            .iter()
            .any(|o| o.state != "done" && o.state != "cancelled")
        {
            return Ok(None);
        }
        let line = |o: &EarlierOrder| {
            format!(
                "{} {}: {}",
                o.code(),
                o.title,
                fit::clip(&o.outcome, OUTCOME_CHARS)
            )
        };
        let done: Vec<String> = orders.iter().filter(|o| o.done()).map(line).collect();
        // A dropped order of an earlier batch was planned again; one of the last batch is work the piece lacks.
        let last = orders.last().map_or(0, |o| o.batch);
        let left_out = orders
            .iter()
            .filter(|o| o.batch == last && o.dropped())
            .map(|o| format!("Left out: {}", line(o)));
        let outcome: Vec<String> = done.iter().cloned().chain(left_out).collect();
        // Finished work that has a branch to move goes back to the queue: the piece is done once it is integrated.
        let touches = touches.filter(|_| !done.is_empty());
        let (state, stage) = match (done.is_empty(), touches) {
            (true, _) => ("cancelled", "cancelled"),
            (false, Some(_)) => ("todo", "queued"),
            (false, None) => ("done", "done"),
        };
        let task: Task = sqlx::query_as(
            "UPDATE tasks SET state = ?2, stage = ?5, outcome = ?3, updated_at = ?4, state_changed_at = ?4,
               integration = CASE WHEN ?6 IS NULL THEN integration ELSE 'pending' END,
               touches = coalesce(?6, touches)
             WHERE id = ?1 RETURNING *",
        )
        .bind(piece_id)
        .bind(state)
        .bind(outcome.join("\n"))
        .bind(now)
        .bind(stage)
        .bind(touches)
        .fetch_one(&mut *tx)
        .await?;
        crate::board::deliver_when_done(&mut tx, &task, now).await?;
        tx.commit().await?;
        let branch = task.branch.clone();
        Ok(Some((task, branch)))
    }

    async fn cascade(&self, piece_id: i64, state: &str) -> Result<Cascaded, sqlx::Error> {
        if followed_from(state).is_none() {
            return Ok(Cascaded::default());
        }
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let mut out = Cascaded {
            working: orders_follow(&mut tx, piece_id, state, now).await?,
            asked: Vec::new(),
        };
        if state == "cancelled" {
            // The pieces it asked for have no one left to deliver to.
            let asked = crate::board::cancel_asked(&mut tx, &[piece_id], now).await?;
            out.working.extend(asked.working);
            out.asked = asked.pieces;
        }
        tx.commit().await?;
        if state == "todo" {
            out.working.clear();
        }
        Ok(out)
    }

    async fn head_summaries(&self, plan_id: i64) -> Result<HashMap<i64, String>, sqlx::Error> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT h.piece_id, h.summary FROM head_plans h JOIN direction_tasks dt ON dt.task_id = h.piece_id
             WHERE dt.plan_id = ? AND h.batch = (SELECT max(batch) FROM head_plans WHERE piece_id = h.piece_id)",
        )
        .bind(plan_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    async fn audit_request(&self, task_id: i64) -> Result<Option<AuditRequest>, sqlx::Error> {
        sqlx::query_as(
            "SELECT r.number, r.fallback, r.fallback_model, r.fallback_reason
             FROM tasks t JOIN requests r ON r.id = t.request_id WHERE t.id = ?",
        )
        .bind(task_id)
        .fetch_optional(&self.pool)
        .await
    }

    async fn audit_orders(&self, task_id: i64) -> Result<Vec<AuditOrder>, sqlx::Error> {
        sqlx::query_as(concat!(
            "SELECT t.id AS task_id, t.title, w.formation, w.unrestricted, t.state
             FROM work_orders w JOIN tasks t ON t.id = w.task_id
             WHERE w.task_id IN (",
            audited_orders!(),
            ") ORDER BY w.position"
        ))
        .bind(task_id)
        .fetch_all(&self.pool)
        .await
    }

    async fn audit_vetoes(&self, task_id: i64) -> Result<Vec<AuditVeto>, sqlx::Error> {
        let rows: Vec<(i64, String, String, String, String)> = sqlx::query_as(concat!(
            "SELECT v.task_id, v.verdict, v.broken, v.reason, v.model FROM veto_checks v
             WHERE v.id IN (SELECT max(id) FROM veto_checks WHERE task_id IN (",
            audited_orders!(),
            ") GROUP BY task_id)"
        ))
        .bind(task_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(task_id, verdict, broken, reason, model)| AuditVeto {
                task_id,
                verdict,
                broken: list(&broken),
                reason,
                model,
            })
            .collect())
    }

    async fn audit_runs(&self, task_id: i64) -> Result<Vec<AuditRun>, sqlx::Error> {
        sqlx::query_as(concat!(
            "SELECT ",
            audit_run_columns!(),
            " FROM runs r WHERE r.task_id IN (",
            audited_orders!(),
            ") ORDER BY r.started_at, r.id"
        ))
        .bind(task_id)
        .fetch_all(&self.pool)
        .await
    }

    async fn audit_head_runs(&self, piece_id: i64) -> Result<Vec<AuditRun>, sqlx::Error> {
        sqlx::query_as(concat!(
            "SELECT ",
            audit_run_columns!(),
            " FROM runs r WHERE r.task_id = ?1 AND r.role IN ('head', 'head_review', 'vigia')
               AND NOT EXISTS (SELECT 1 FROM work_orders WHERE task_id = ?1)
             ORDER BY r.started_at, r.id"
        ))
        .bind(piece_id)
        .fetch_all(&self.pool)
        .await
    }
}
