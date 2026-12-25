//! Work orders in the database: a task row (its parent is the piece) plus a `work_orders` row, written together;
//! the head's summary per batch; what a head and a starling read; and the end of a piece.

use std::collections::HashMap;
use std::future::Future;

use serde::Serialize;

use super::fit::{self, Order, Part};
use crate::db::{Sqlite, now_ms};
use crate::work::Task;

/// How much of a delivery or an outcome a head reads on its board, per entry.
const BOARD_CHARS: usize = 2000;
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
       w.verdict, w.verdict_note
     FROM work_orders w JOIN tasks t ON t.id = w.task_id"
    };
}

/// What a head reads on its department board.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeadBoard {
    /// What the pieces this one waits for delivered: one entry per piece, and one per report of theirs.
    pub delivery: Vec<String>,
    /// The department's other open pieces in the project.
    pub open: Vec<String>,
}

/// The work orders a head wrote, to store.
pub struct NewOrders<'a> {
    pub piece_id: i64,
    pub department: &'a str,
    pub summary: &'a str,
    pub settled: &'a [String],
    pub plan_text: &'a str,
    pub orders: &'a [Order],
}

pub trait OrderStore: Clone + Send + Sync + 'static {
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
    fn set_delivery(
        &self,
        task_id: i64,
        text: &str,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// End a piece whose latest batch of orders is all done or cancelled, in one transaction: done when at least one
    /// is done (its outcome one line per done order), else cancelled. Returns it with its branch; None when it is
    /// not waiting on orders or some are still open.
    fn finish_piece(
        &self,
        piece_id: i64,
        touches: Option<&str>,
    ) -> impl Future<Output = Result<Option<(Task, String)>, sqlx::Error>> + Send;
    /// The owner paused (`paused`), resumed (`todo`) or cancelled (`cancelled`) a piece: its open orders follow.
    /// Returns the ids of those that were working, so their agents can be stopped.
    fn cascade(
        &self,
        piece_id: i64,
        state: &str,
    ) -> impl Future<Output = Result<Vec<i64>, sqlx::Error>> + Send;
    /// The latest head summary of each piece of a plan, by piece id.
    fn head_summaries(
        &self,
        plan_id: i64,
    ) -> impl Future<Output = Result<HashMap<i64, String>, sqlx::Error>> + Send;
    /// The language of the request the piece was filed for, when it has one.
    fn piece_language(
        &self,
        piece_id: i64,
    ) -> impl Future<Output = Result<Option<String>, sqlx::Error>> + Send;
}

impl OrderStore for Sqlite {
    async fn piece_language(&self, piece_id: i64) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT r.language FROM requests r JOIN tasks t ON t.request_id = r.id
             WHERE t.id = ? AND trim(r.language) <> ''",
        )
        .bind(piece_id)
        .fetch_optional(&self.pool)
        .await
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
        let (batch, base): (i64, i64) = sqlx::query_as(
            "SELECT coalesce(max(batch), 0) + 1, coalesce(max(position), 0) FROM work_orders WHERE piece_id = ?",
        )
        .bind(piece.id)
        .fetch_one(&mut *tx)
        .await?;
        let mut ids: Vec<i64> = Vec::new();
        for o in new.orders {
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
                                         created_at, bar, parts, models, positions, legs)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(id)
            .bind(piece.id)
            .bind(batch)
            .bind(base + o.position)
            .bind(&o.specialty)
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

    async fn head_board(&self, piece_id: i64, department: &str) -> Result<HeadBoard, sqlx::Error> {
        #[allow(clippy::type_complexity)]
        let delivered: Vec<(i64, String, String, String, String, Option<i64>, Option<String>, Option<String>)> =
            sqlx::query_as(
                "SELECT d.id, d.title, d.department, d.state, d.outcome, w.position, o.title, w.delivery
                 FROM task_dependencies x JOIN tasks d ON d.id = x.depends_on
                 LEFT JOIN work_orders w ON w.piece_id = d.id AND w.delivers = 'report' AND w.delivery <> ''
                 LEFT JOIN tasks o ON o.id = w.task_id AND o.state = 'done'
                 WHERE x.task_id = ? ORDER BY d.id, w.position",
            )
            .bind(piece_id)
            .fetch_all(&self.pool)
            .await?;
        let mut board = HeadBoard::default();
        let mut last = None;
        for (id, title, dept, state, outcome, position, order_title, delivery) in delivered {
            if last != Some(id) {
                last = Some(id);
                let mut line = format!("{title} ({dept}, {state})");
                if !outcome.trim().is_empty() {
                    line.push_str(&format!(": {}", fit::clip(&outcome, BOARD_CHARS)));
                }
                board.delivery.push(line);
            }
            if let (Some(position), Some(order_title), Some(delivery)) =
                (position, order_title, delivery)
            {
                board.delivery.push(format!(
                    "{} {order_title} (a report for {title}): {}",
                    fit::code(id, position),
                    fit::clip(&delivery, BOARD_CHARS)
                ));
            }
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
        let orders: Vec<(i64, String, String, String)> = sqlx::query_as(
            "SELECT w.position, t.title, t.state, t.outcome FROM work_orders w JOIN tasks t ON t.id = w.task_id
             WHERE w.piece_id = ?1 AND w.batch = (SELECT max(batch) FROM work_orders WHERE piece_id = ?1)
             ORDER BY w.position",
        )
        .bind(piece_id)
        .fetch_all(&mut *tx)
        .await?;
        // None left (the owner deleted them) is as good as all cancelled: there is nothing more to wait for.
        if orders
            .iter()
            .any(|(_, _, state, _)| state != "done" && state != "cancelled")
        {
            return Ok(None);
        }
        let done: Vec<String> = orders
            .iter()
            .filter(|(_, _, state, _)| state == "done")
            .map(|(position, title, _, outcome)| {
                format!(
                    "{} {title}: {}",
                    fit::code(piece_id, *position),
                    fit::clip(outcome, OUTCOME_CHARS)
                )
            })
            .collect();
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
        .bind(done.join("\n"))
        .bind(now)
        .bind(stage)
        .bind(touches)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        let branch = task.branch.clone();
        Ok(Some((task, branch)))
    }

    async fn cascade(&self, piece_id: i64, state: &str) -> Result<Vec<i64>, sqlx::Error> {
        let now = now_ms();
        let from: &[&str] = match state {
            "paused" => &["todo", "working", "blocked"],
            "todo" => &["paused"],
            "cancelled" => &["todo", "working", "blocked", "paused", "waiting_user"],
            _ => return Ok(Vec::new()),
        };
        let from = serde_json::to_string(from).unwrap_or_else(|_| "[]".into());
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let working: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM tasks WHERE parent_id = ? AND state = 'working' ORDER BY id",
        )
        .bind(piece_id)
        .fetch_all(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE tasks SET state = ?2, updated_at = ?3, state_changed_at = ?3,
               blocked_by_decision = CASE WHEN ?2 = 'cancelled' THEN NULL ELSE blocked_by_decision END
             WHERE parent_id = ?1 AND state IN (SELECT value FROM json_each(?4))",
        )
        .bind(piece_id)
        .bind(state)
        .bind(now)
        .bind(&from)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(if state == "todo" { Vec::new() } else { working })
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
}
