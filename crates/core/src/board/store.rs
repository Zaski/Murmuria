//! Board posts in the database: writing a post, the deliveries a finished piece hands on, and what a piece and a
//! project read.

use std::future::Future;

use serde::Serialize;
use sqlx::SqliteConnection;

use crate::db::Sqlite;
use crate::orders::{DEFAULT_DEPARTMENT, fit};
use crate::work::Task;

/// How much of a piece's outcome or of a report's delivery a delivery post keeps, per entry.
const DELIVERY_CHARS: usize = 2000;
/// How many posts the project board shows.
const BOARD_LIMIT: i64 = 200;

/// A post to write. `kind` is `ask` or `delivery`; the database refuses an ask to the asker's own department.
pub struct NewPost<'a> {
    pub project_id: i64,
    pub request_id: Option<i64>,
    pub kind: &'a str,
    pub from_department: &'a str,
    pub to_department: &'a str,
    pub from_piece: Option<i64>,
    pub for_piece: Option<i64>,
    pub reply_to: Option<i64>,
    pub title: &'a str,
    pub body: &'a str,
    pub done_when: &'a str,
    pub created_at: i64,
}

/// A piece a post names.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PieceRef {
    pub id: i64,
    pub title: String,
    pub state: String,
}

/// A post as a piece or the project board reads it, with the names a reader needs.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardPostView {
    pub id: i64,
    pub kind: String,
    pub from_department: String,
    pub from_name: String,
    pub from_head: String,
    pub to_department: String,
    pub to_name: String,
    pub to_head: String,
    pub from_piece: Option<PieceRef>,
    pub for_piece: Option<PieceRef>,
    pub reply_to: Option<i64>,
    pub request_number: Option<i64>,
    pub title: String,
    pub body: String,
    pub done_when: String,
    pub created_at: i64,
}

/// Write a post and return its id. Takes a connection so a store can call it inside its own transaction.
pub async fn insert_post(conn: &mut SqliteConnection, p: &NewPost<'_>) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO board_posts(project_id, request_id, kind, from_department, to_department, from_piece, for_piece,
                                 reply_to, title, body, done_when, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(p.project_id)
    .bind(p.request_id)
    .bind(p.kind)
    .bind(p.from_department)
    .bind(p.to_department)
    .bind(p.from_piece)
    .bind(p.for_piece)
    .bind(p.reply_to)
    .bind(p.title)
    .bind(p.body)
    .bind(p.done_when)
    .bind(p.created_at)
    .fetch_one(conn)
    .await
}

/// What cancelling the asked pieces of a cancelled piece did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CancelledAsks {
    /// The asked pieces cancelled, at every depth.
    pub pieces: Vec<i64>,
    /// Their work orders that were working, so their agents can be stopped.
    pub working: Vec<i64>,
}

/// Pieces cancelled: the pieces they asked for that are still open and not running (todo, paused, blocked or
/// waiting for the owner) are cancelled with their open work orders, and so on down the asks. Call it in the
/// transaction that cancels `pieces`.
pub async fn cancel_asked(
    conn: &mut SqliteConnection,
    pieces: &[i64],
    now: i64,
) -> Result<CancelledAsks, sqlx::Error> {
    let mut out = CancelledAsks::default();
    let mut askers = pieces.to_vec();
    while let Some(asker) = askers.pop() {
        let asked: Vec<i64> = sqlx::query_scalar(
            "UPDATE tasks SET state = 'cancelled', updated_at = ?2, state_changed_at = ?2, blocked_by_decision = NULL
             WHERE id IN (SELECT for_piece FROM board_posts WHERE kind = 'ask' AND from_piece = ?1)
               AND parent_id IS NULL AND state IN ('todo', 'paused', 'blocked', 'waiting_user')
             RETURNING id",
        )
        .bind(asker)
        .bind(now)
        .fetch_all(&mut *conn)
        .await?;
        for piece in asked {
            out.working
                .extend(crate::orders::store::orders_follow(conn, piece, "cancelled", now).await?);
            out.pieces.push(piece);
            askers.push(piece);
        }
    }
    Ok(out)
}

/// A finished piece hands its delivery to every piece that waits for it: one `delivery` post per dependent piece
/// (an order, which has a parent, is not one), from the piece's department to the dependent's (the default department
/// for a piece that names none), answering the dependent's ask when it made one. The body is the piece's outcome plus
/// a line per done report order of its latest batch; a piece with nothing to hand over posts nothing. A second call
/// adds nothing. Returns the new post ids.
pub async fn post_deliveries(
    conn: &mut SqliteConnection,
    piece_id: i64,
    now: i64,
) -> Result<Vec<i64>, sqlx::Error> {
    let piece: Option<(i64, Option<i64>, String, String, String)> = sqlx::query_as(
        "SELECT project_id, request_id, title, department, outcome FROM tasks WHERE id = ?",
    )
    .bind(piece_id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((project_id, request_id, title, department, outcome)) = piece else {
        return Ok(Vec::new());
    };
    let reports: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT w.position, o.title, w.delivery
         FROM work_orders w JOIN tasks o ON o.id = w.task_id
         WHERE w.piece_id = ?1 AND w.delivers = 'report' AND w.delivery <> '' AND o.state = 'done'
           AND w.batch = (SELECT max(batch) FROM work_orders WHERE piece_id = ?1)
         ORDER BY w.position",
    )
    .bind(piece_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut lines = Vec::new();
    if !outcome.trim().is_empty() {
        lines.push(fit::clip(&outcome, DELIVERY_CHARS));
    }
    for (position, order_title, delivery) in reports {
        lines.push(format!(
            "{} {order_title}: {}",
            fit::code(piece_id, position),
            fit::clip(&delivery, DELIVERY_CHARS)
        ));
    }
    let body = lines.join("\n");
    if body.trim().is_empty() || title.trim().is_empty() {
        return Ok(Vec::new());
    }
    // A piece that names no department is the default department's, as its head is.
    let department = if department.is_empty() {
        DEFAULT_DEPARTMENT.to_owned()
    } else {
        department
    };
    let dependents: Vec<(i64, String)> = sqlx::query_as(
        "SELECT t.id, CASE WHEN t.department = '' THEN ?2 ELSE t.department END
         FROM task_dependencies x JOIN tasks t ON t.id = x.task_id
         WHERE x.depends_on = ?1 AND t.parent_id IS NULL ORDER BY t.id",
    )
    .bind(piece_id)
    .bind(DEFAULT_DEPARTMENT)
    .fetch_all(&mut *conn)
    .await?;
    let mut ids = Vec::new();
    for (dependent, to_department) in dependents {
        let id: Option<i64> = sqlx::query_scalar(
            "INSERT OR IGNORE INTO board_posts(project_id, request_id, kind, from_department, to_department,
                                               from_piece, for_piece, reply_to, title, body, created_at)
             VALUES (?1, ?2, 'delivery', ?3, ?4, ?5, ?6,
                     (SELECT max(a.id) FROM board_posts a
                      WHERE a.kind = 'ask' AND a.for_piece = ?5 AND a.from_piece = ?6),
                     ?7, ?8, ?9)
             RETURNING id",
        )
        .bind(project_id)
        .bind(request_id)
        .bind(&department)
        .bind(&to_department)
        .bind(piece_id)
        .bind(dependent)
        .bind(&title)
        .bind(&body)
        .bind(now)
        .fetch_optional(&mut *conn)
        .await?;
        ids.extend(id);
    }
    Ok(ids)
}

/// What a task that has just been set hands on: a done piece posts its deliveries, anything else nothing. Call it in
/// the transaction that settles the task.
pub async fn deliver_when_done(
    conn: &mut SqliteConnection,
    task: &Task,
    now: i64,
) -> Result<(), sqlx::Error> {
    if task.state == "done" && task.parent_id.is_none() {
        post_deliveries(conn, task.id, now).await?;
    }
    Ok(())
}

pub trait BoardStore: Clone + Send + Sync + 'static {
    /// What a piece reads: the posts addressed to it and the asks it made, by id. Never a post between other pieces.
    fn posts_for_piece(
        &self,
        piece_id: i64,
    ) -> impl Future<Output = Result<Vec<BoardPostView>, sqlx::Error>> + Send;
    /// The project's board, newest first, at most 200 posts.
    fn project_board(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<BoardPostView>, sqlx::Error>> + Send;
}

/// The name or the head of a department key: the project's own row first, else the house's.
macro_rules! department_field {
    ($key:literal, $field:literal) => {
        concat!(
            "coalesce((SELECT d.",
            $field,
            " FROM departments d WHERE d.key = ",
            $key,
            " AND (d.project_id IS NULL OR d.project_id = p.project_id)
              ORDER BY d.project_id IS NULL LIMIT 1), '')"
        )
    };
}
pub(crate) use department_field;

/// A board query up to its `WHERE`: the post, its departments' names and heads, its pieces and its request.
macro_rules! view_select {
    () => {
        concat!(
            "SELECT p.id, p.kind, p.from_department, ",
            department_field!("p.from_department", "name"),
            " AS from_name, ",
            department_field!("p.from_department", "head"),
            " AS from_head, p.to_department, ",
            department_field!("p.to_department", "name"),
            " AS to_name, ",
            department_field!("p.to_department", "head"),
            " AS to_head,
                    p.from_piece, f.title AS from_title, f.state AS from_state,
                    p.for_piece, t.title AS for_title, t.state AS for_state,
                    p.reply_to, r.number AS request_number, p.title, p.body, p.done_when, p.created_at
             FROM board_posts p
             LEFT JOIN tasks f ON f.id = p.from_piece
             LEFT JOIN tasks t ON t.id = p.for_piece
             LEFT JOIN requests r ON r.id = p.request_id"
        )
    };
}

/// One board row with its piece columns flat.
#[derive(sqlx::FromRow)]
struct ViewRow {
    id: i64,
    kind: String,
    from_department: String,
    from_name: String,
    from_head: String,
    to_department: String,
    to_name: String,
    to_head: String,
    from_piece: Option<i64>,
    from_title: Option<String>,
    from_state: Option<String>,
    for_piece: Option<i64>,
    for_title: Option<String>,
    for_state: Option<String>,
    reply_to: Option<i64>,
    request_number: Option<i64>,
    title: String,
    body: String,
    done_when: String,
    created_at: i64,
}

fn piece_ref(id: Option<i64>, title: Option<String>, state: Option<String>) -> Option<PieceRef> {
    Some(PieceRef {
        id: id?,
        title: title?,
        state: state?,
    })
}

impl From<ViewRow> for BoardPostView {
    fn from(r: ViewRow) -> Self {
        Self {
            id: r.id,
            kind: r.kind,
            from_department: r.from_department,
            from_name: r.from_name,
            from_head: r.from_head,
            to_department: r.to_department,
            to_name: r.to_name,
            to_head: r.to_head,
            from_piece: piece_ref(r.from_piece, r.from_title, r.from_state),
            for_piece: piece_ref(r.for_piece, r.for_title, r.for_state),
            reply_to: r.reply_to,
            request_number: r.request_number,
            title: r.title,
            body: r.body,
            done_when: r.done_when,
            created_at: r.created_at,
        }
    }
}

impl BoardStore for Sqlite {
    async fn posts_for_piece(&self, piece_id: i64) -> Result<Vec<BoardPostView>, sqlx::Error> {
        let rows: Vec<ViewRow> = sqlx::query_as(concat!(
            view_select!(),
            " WHERE p.for_piece = ?1 OR (p.from_piece = ?1 AND p.kind = 'ask') ORDER BY p.id"
        ))
        .bind(piece_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(BoardPostView::from).collect())
    }

    async fn project_board(&self, project: i64) -> Result<Vec<BoardPostView>, sqlx::Error> {
        let rows: Vec<ViewRow> = sqlx::query_as(concat!(
            view_select!(),
            " WHERE p.project_id = ? ORDER BY p.id DESC LIMIT ?"
        ))
        .bind(project)
        .bind(BOARD_LIMIT)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(BoardPostView::from).collect())
    }
}
