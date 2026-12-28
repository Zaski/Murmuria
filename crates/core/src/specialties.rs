//! Specialties a department head creates for one piece of work. A starling one can be assigned like a house
//! specialty; a song one is know-how a starling carries. It is temporary while its piece lives; when the piece
//! ends, Silbo keeps or drops it in a decision already decided, which the owner can reverse. A dropped one stays as
//! a record.

use std::future::Future;

use crate::db::{Sqlite, now_ms};
use crate::departments::{free_key, slug};
use crate::work::{NewDecision, insert_decision};

pub mod silbo;
mod sweep;

pub use sweep::{owner_chose, spawn_sweep, sweep};

/// What a custom specialty is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A specialty a head can assign an order to.
    Starling,
    /// Know-how a starling carries.
    Song,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Starling => "starling",
            Kind::Song => "song",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "starling" => Some(Kind::Starling),
            "song" => Some(Kind::Song),
            _ => None,
        }
    }
}

/// Where a custom specialty stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Lives with its piece.
    Temporary,
    /// Silbo kept it, or the owner reversed a drop: it is now like a house specialty of the project.
    Kept,
    /// Let go; the row stays as a record.
    Dropped,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Temporary => "temporary",
            State::Kept => "kept",
            State::Dropped => "dropped",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "temporary" => Some(State::Temporary),
            "kept" => Some(State::Kept),
            "dropped" => Some(State::Dropped),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomSpecialty {
    pub id: i64,
    pub project_id: i64,
    pub department_id: i64,
    /// The piece that created it.
    pub task_id: i64,
    pub key: String,
    pub name: String,
    pub kind: Kind,
    /// What it does.
    pub description: String,
    /// References of the songs it carries.
    pub songs: Vec<String>,
    pub state: State,
    pub reason: String,
    /// The decision where Silbo kept or dropped it (the owner can reverse it there).
    pub decision_id: Option<i64>,
    pub created_at: i64,
}

/// A work order that used a custom specialty, and how it stands.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SpecialtyOrder {
    pub id: i64,
    pub title: String,
    pub state: String,
    pub outcome: String,
}

/// A specialty a head creates; its key comes from its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewCustom {
    pub project_id: i64,
    pub department_id: i64,
    pub task_id: i64,
    pub name: String,
    pub kind: Kind,
    pub description: String,
    pub songs: Vec<String>,
}

/// The custom specialties one work order was written with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderSpecialties {
    /// The starling one it is assigned to, if its specialty is custom.
    pub specialty: Option<CustomSpecialty>,
    /// The song ones it carries, in the head's order.
    pub songs: Vec<CustomSpecialty>,
}

pub trait SpecialtyStore: Clone + Send + Sync + 'static {
    /// Store a new temporary specialty under a key free in its department.
    fn create_specialty(
        &self,
        new: NewCustom,
    ) -> impl Future<Output = Result<CustomSpecialty, sqlx::Error>> + Send;
    /// The custom specialties a work order uses, whatever their state now.
    fn order_specialties(
        &self,
        task: i64,
    ) -> impl Future<Output = Result<OrderSpecialties, sqlx::Error>> + Send;
    /// What a piece created, oldest first.
    fn specialties_by_task(
        &self,
        task: i64,
    ) -> impl Future<Output = Result<Vec<CustomSpecialty>, sqlx::Error>> + Send;
    /// The work orders that used a specialty (assigned to it, or carrying its song), oldest first.
    fn specialty_orders(
        &self,
        id: i64,
    ) -> impl Future<Output = Result<Vec<SpecialtyOrder>, sqlx::Error>> + Send;
    /// A project's specialties but the dropped ones, oldest first.
    fn specialties_by_project(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<CustomSpecialty>, sqlx::Error>> + Send;
    /// What a decision asks about.
    fn specialties_by_decision(
        &self,
        decision: i64,
    ) -> impl Future<Output = Result<Vec<CustomSpecialty>, sqlx::Error>> + Send;
    /// The temporary ones whose piece is done or cancelled.
    fn ended_temporary_specialties(
        &self,
    ) -> impl Future<Output = Result<Vec<CustomSpecialty>, sqlx::Error>> + Send;
    /// File `decision` (already decided) and move the specialty to `state` with `reason` in one transaction, if it is
    /// still temporary and belongs to `project`: the decision's id, or None when nothing was settled (so a specialty is
    /// never settled twice).
    fn settle_specialty(
        &self,
        id: i64,
        project: i64,
        state: State,
        reason: &str,
        decision: NewDecision,
    ) -> impl Future<Output = Result<Option<i64>, sqlx::Error>> + Send;
    /// Move one to `state` with its reason and the decision that asked; true only when something changed.
    fn set_specialty_state(
        &self,
        id: i64,
        state: State,
        reason: &str,
        decision: Option<i64>,
    ) -> impl Future<Output = Result<bool, sqlx::Error>> + Send;
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    project_id: i64,
    department_id: i64,
    task_id: i64,
    key: String,
    name: String,
    kind: String,
    description: String,
    songs: String,
    state: String,
    reason: String,
    decision_id: Option<i64>,
    created_at: i64,
}

/// Every column of `custom_specialties` that [`Row`] reads, each one after `$p` (a table alias, or nothing).
macro_rules! custom_columns {
    ($p:literal) => {
        concat!(
            $p,
            "id, ",
            $p,
            "project_id, ",
            $p,
            "department_id, ",
            $p,
            "task_id, ",
            $p,
            "key, ",
            $p,
            "name, ",
            $p,
            "kind, ",
            $p,
            "description, ",
            $p,
            "songs, ",
            $p,
            "state, ",
            $p,
            "reason, ",
            $p,
            "decision_id, ",
            $p,
            "created_at"
        )
    };
}

/// A literal SELECT of every column of `custom_specialties c` followed by `$tail`: the SQL stays a static string.
macro_rules! select_custom {
    ($($tail:tt)+) => {
        concat!(
            "SELECT ",
            custom_columns!("c."),
            " FROM custom_specialties c ",
            $($tail)+
        )
    };
}

fn corrupt(what: &str, value: &str) -> sqlx::Error {
    sqlx::Error::Decode(format!("custom specialty has an unknown {what}: {value}").into())
}

impl TryFrom<Row> for CustomSpecialty {
    type Error = sqlx::Error;

    fn try_from(r: Row) -> Result<Self, Self::Error> {
        Ok(Self {
            kind: Kind::parse(&r.kind).ok_or_else(|| corrupt("kind", &r.kind))?,
            state: State::parse(&r.state).ok_or_else(|| corrupt("state", &r.state))?,
            songs: serde_json::from_str(&r.songs).map_err(|e| sqlx::Error::Decode(e.into()))?,
            id: r.id,
            project_id: r.project_id,
            department_id: r.department_id,
            task_id: r.task_id,
            key: r.key,
            name: r.name,
            description: r.description,
            reason: r.reason,
            decision_id: r.decision_id,
            created_at: r.created_at,
        })
    }
}

impl Sqlite {
    /// The rows `sql` (built by `select_custom!`) gives for one bound value, if any.
    async fn specialties_where(
        &self,
        sql: &'static str,
        bind: Option<i64>,
    ) -> Result<Vec<CustomSpecialty>, sqlx::Error> {
        let mut query = sqlx::query_as::<_, Row>(sql);
        if let Some(b) = bind {
            query = query.bind(b);
        }
        query
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .map(CustomSpecialty::try_from)
            .collect()
    }
}

/// Store a new temporary specialty under a key free in its department, inside the caller's transaction. The caller
/// sees to it that the department and the piece belong to `new.project_id`.
pub(crate) async fn insert_custom(
    conn: &mut sqlx::SqliteConnection,
    new: &NewCustom,
) -> Result<CustomSpecialty, sqlx::Error> {
    // The department's own keys, and those its project's pieces gave before, dropped ones too: the unique key
    // spans every state.
    let taken: Vec<String> = sqlx::query_scalar(
        "SELECT key FROM specialties WHERE department_id = ?1
         UNION ALL
         SELECT key FROM custom_specialties WHERE project_id = ?2 AND department_id = ?1",
    )
    .bind(new.department_id)
    .bind(new.project_id)
    .fetch_all(&mut *conn)
    .await?;
    let key = free_key(&slug(&new.name), &taken);
    let songs = serde_json::to_string(&new.songs).map_err(|e| sqlx::Error::Encode(e.into()))?;
    let row: Row = sqlx::query_as(concat!(
        "INSERT INTO custom_specialties(project_id, department_id, task_id, key, name, kind, description, songs,
                                        created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING ",
        custom_columns!("")
    ))
    .bind(new.project_id)
    .bind(new.department_id)
    .bind(new.task_id)
    .bind(&key)
    .bind(&new.name)
    .bind(new.kind.as_str())
    .bind(&new.description)
    .bind(songs)
    .bind(now_ms())
    .fetch_one(&mut *conn)
    .await?;
    row.try_into()
}

/// The kept song specialties of a department in a project, by id, inside the caller's transaction.
pub(crate) async fn kept_songs_of(
    conn: &mut sqlx::SqliteConnection,
    project: i64,
    department_id: i64,
) -> Result<Vec<CustomSpecialty>, sqlx::Error> {
    sqlx::query_as::<_, Row>(select_custom!(
        "WHERE c.project_id = ?1 AND c.department_id = ?2 AND c.state = 'kept' AND c.kind = 'song' ORDER BY c.id"
    ))
    .bind(project)
    .bind(department_id)
    .fetch_all(conn)
    .await?
    .into_iter()
    .map(CustomSpecialty::try_from)
    .collect()
}

impl SpecialtyStore for Sqlite {
    async fn create_specialty(&self, new: NewCustom) -> Result<CustomSpecialty, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let made = insert_custom(&mut tx, &new).await?;
        tx.commit().await?;
        Ok(made)
    }

    async fn order_specialties(&self, task: i64) -> Result<OrderSpecialties, sqlx::Error> {
        // The custom key in work_orders.specialty, looked up in the order's own project and department. No state
        // filter: the order was written with it.
        let specialty = self
            .specialties_where(
                select_custom!(
                    "JOIN tasks t ON t.id = ?1 JOIN work_orders w ON w.task_id = t.id
                     WHERE c.project_id = t.project_id AND c.key = w.specialty AND c.kind = 'starling'
                       AND c.department_id = ",
                    crate::departments::project_department!("t.department", "t.project_id")
                ),
                Some(task),
            )
            .await?
            .pop();
        // The song ones in the order the head listed them, from the order's project only.
        let songs = self
            .specialties_where(
                select_custom!(
                    "JOIN tasks t ON t.id = ?1 JOIN work_orders w ON w.task_id = t.id, json_each(w.custom_songs) j
                     WHERE c.id = j.value AND c.project_id = t.project_id AND c.kind = 'song' ORDER BY j.key"
                ),
                Some(task),
            )
            .await?;
        Ok(OrderSpecialties { specialty, songs })
    }

    async fn specialties_by_task(&self, task: i64) -> Result<Vec<CustomSpecialty>, sqlx::Error> {
        self.specialties_where(
            select_custom!("WHERE c.task_id = ? ORDER BY c.id"),
            Some(task),
        )
        .await
    }

    async fn specialty_orders(&self, id: i64) -> Result<Vec<SpecialtyOrder>, sqlx::Error> {
        sqlx::query_as(concat!(
            "SELECT t.id, t.title, t.state, t.outcome
             FROM custom_specialties c
             JOIN tasks t ON t.project_id = c.project_id
             JOIN work_orders w ON w.task_id = t.id
             WHERE c.id = ?1
               AND ((c.kind = 'song' AND EXISTS (SELECT 1 FROM json_each(w.custom_songs) j WHERE j.value = c.id))
                 OR (c.kind = 'starling' AND w.specialty = c.key
                     AND c.department_id = ",
            crate::departments::project_department!("t.department", "t.project_id"),
            "))
             ORDER BY t.id"
        ))
        .bind(id)
        .fetch_all(&self.pool)
        .await
    }

    async fn specialties_by_project(
        &self,
        project: i64,
    ) -> Result<Vec<CustomSpecialty>, sqlx::Error> {
        self.specialties_where(
            select_custom!("WHERE c.project_id = ? AND c.state <> 'dropped' ORDER BY c.id"),
            Some(project),
        )
        .await
    }

    async fn specialties_by_decision(
        &self,
        decision: i64,
    ) -> Result<Vec<CustomSpecialty>, sqlx::Error> {
        self.specialties_where(
            select_custom!("WHERE c.decision_id = ? ORDER BY c.id"),
            Some(decision),
        )
        .await
    }

    async fn ended_temporary_specialties(&self) -> Result<Vec<CustomSpecialty>, sqlx::Error> {
        self.specialties_where(
            select_custom!(
                "JOIN tasks t ON t.id = c.task_id
             WHERE c.state = 'temporary' AND t.state IN ('done', 'cancelled') ORDER BY c.id"
            ),
            None,
        )
        .await
    }

    async fn settle_specialty(
        &self,
        id: i64,
        project: i64,
        state: State,
        reason: &str,
        decision: NewDecision,
    ) -> Result<Option<i64>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let now = now_ms();
        let decision_id = insert_decision(&mut tx, project, &decision, now).await?;
        let done = sqlx::query(
            "UPDATE custom_specialties SET state = ?, reason = ?, decision_id = ?
             WHERE id = ? AND project_id = ? AND state = 'temporary'",
        )
        .bind(state.as_str())
        .bind(reason)
        .bind(decision_id)
        .bind(id)
        .bind(project)
        .execute(&mut *tx)
        .await?;
        // Not temporary any more (settled meanwhile): the decision goes with the rolled-back transaction.
        if done.rows_affected() == 0 {
            return Ok(None);
        }
        tx.commit().await?;
        Ok(Some(decision_id))
    }

    async fn set_specialty_state(
        &self,
        id: i64,
        state: State,
        reason: &str,
        decision: Option<i64>,
    ) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "UPDATE custom_specialties SET state = ?2, reason = ?3, decision_id = ?4
             WHERE id = ?1 AND (state <> ?2 OR reason <> ?3 OR decision_id IS NOT ?4)",
        )
        .bind(id)
        .bind(state.as_str())
        .bind(reason)
        .bind(decision)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::store;
    use crate::departments::{DepartmentStore, assignable};

    struct World {
        db: Sqlite,
        dir: std::path::PathBuf,
        project: i64,
        department: i64,
        task: i64,
    }

    async fn world(tag: &str) -> World {
        let (db, dir) = store(tag).await;
        let project: i64 = sqlx::query_scalar(
            "INSERT INTO projects(name, created_at, updated_at) VALUES ('P', 0, 0) RETURNING id",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        let department: i64 =
            sqlx::query_scalar("SELECT id FROM departments WHERE key = 'engineering'")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        let task = task(&db, project, "Piece").await;
        World {
            db,
            dir,
            project,
            department,
            task,
        }
    }

    async fn task(db: &Sqlite, project: i64, title: &str) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO tasks(project_id, title, department, created_at, updated_at, state_changed_at)
             VALUES (?, ?, 'engineering', 0, 0, 0) RETURNING id",
        )
        .bind(project)
        .bind(title)
        .fetch_one(&db.pool)
        .await
        .unwrap()
    }

    impl World {
        fn new_custom(&self, name: &str, kind: Kind) -> NewCustom {
            NewCustom {
                project_id: self.project,
                department_id: self.department,
                task_id: self.task,
                name: name.into(),
                kind,
                description: format!("{name} does its part."),
                songs: vec!["engineering.clean_code".into()],
            }
        }

        async fn create(&self, name: &str, kind: Kind) -> CustomSpecialty {
            self.db
                .create_specialty(self.new_custom(name, kind))
                .await
                .unwrap()
        }

        async fn finish(self) {
            self.db.pool.close().await;
            let _ = std::fs::remove_dir_all(self.dir);
        }
    }

    async fn engineering(w: &World) -> crate::departments::DepartmentView {
        w.db.departments(w.project, None)
            .await
            .unwrap()
            .into_iter()
            .find(|d| d.key == "engineering")
            .unwrap()
    }

    #[tokio::test]
    async fn create_returns_the_row_with_its_songs_and_a_slug_key() {
        let w = world("spec-create").await;
        let made = w.create("Rust Async Expert!", Kind::Starling).await;
        assert_eq!(
            (made.key.as_str(), made.state, made.kind, made.decision_id),
            ("rust_async_expert", State::Temporary, Kind::Starling, None)
        );
        assert_eq!(made.songs, ["engineering.clean_code"]);
        assert_eq!(w.db.specialties_by_task(w.task).await.unwrap(), [made]);
        w.finish().await;
    }

    #[tokio::test]
    async fn create_gives_a_unique_key_even_when_the_slug_clashes() {
        let w = world("spec-keys").await;
        let first = w.create("Loom Tuning", Kind::Starling).await;
        let second = w.create("Loom  tuning", Kind::Song).await;
        // «Backend» slugs to the key of a house specialty of the department.
        let house = w.create("Backend", Kind::Starling).await;
        let other_piece = task(&w.db, w.project, "Other").await;
        let later =
            w.db.create_specialty(NewCustom {
                task_id: other_piece,
                ..w.new_custom("loom tuning", Kind::Starling)
            })
            .await
            .unwrap();
        let keys = [&first, &second, &house, &later].map(|s| s.key.as_str());
        assert_eq!(
            keys,
            ["loom_tuning", "loom_tuning_2", "backend_2", "loom_tuning_3"]
        );
        // A dropped one keeps its key taken.
        w.db.set_specialty_state(first.id, State::Dropped, "no", None)
            .await
            .unwrap();
        assert_eq!(
            w.create("Loom Tuning", Kind::Song).await.key,
            "loom_tuning_4"
        );
        w.finish().await;
    }

    #[tokio::test]
    async fn the_same_key_is_free_in_another_project() {
        let w = world("spec-projects").await;
        let other: i64 = sqlx::query_scalar(
            "INSERT INTO projects(name, created_at, updated_at) VALUES ('Q', 0, 0) RETURNING id",
        )
        .fetch_one(&w.db.pool)
        .await
        .unwrap();
        let theirs = task(&w.db, other, "Theirs").await;
        w.create("Loom", Kind::Starling).await;
        let made =
            w.db.create_specialty(NewCustom {
                project_id: other,
                task_id: theirs,
                ..w.new_custom("Loom", Kind::Starling)
            })
            .await
            .unwrap();
        assert_eq!(made.key, "loom");
        w.finish().await;
    }

    #[tokio::test]
    async fn by_project_hides_dropped_rows() {
        let w = world("spec-by-project").await;
        let kept = w.create("Kept one", Kind::Starling).await;
        let dropped = w.create("Dropped one", Kind::Song).await;
        let temporary = w.create("Temporary one", Kind::Starling).await;
        w.db.set_specialty_state(kept.id, State::Kept, "useful", None)
            .await
            .unwrap();
        w.db.set_specialty_state(dropped.id, State::Dropped, "not needed", None)
            .await
            .unwrap();
        let shown = w.db.specialties_by_project(w.project).await.unwrap();
        let keys: Vec<&str> = shown.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["kept_one", "temporary_one"]);
        assert_eq!(shown[1].id, temporary.id);
        // The piece's own list keeps the record.
        assert_eq!(w.db.specialties_by_task(w.task).await.unwrap().len(), 3);
        w.finish().await;
    }

    #[tokio::test]
    async fn set_state_is_idempotent_and_says_whether_it_changed() {
        let w = world("spec-set-state").await;
        let s = w.create("Loom", Kind::Starling).await;
        let decision: i64 = sqlx::query_scalar(
            "INSERT INTO decisions(project_id, title, created_at, updated_at) VALUES (?, 'd', 0, 0) RETURNING id",
        )
        .bind(w.project)
        .fetch_one(&w.db.pool)
        .await
        .unwrap();
        let kept = |reason: &'static str, decision: Option<i64>| {
            w.db.set_specialty_state(s.id, State::Kept, reason, decision)
        };
        assert!(kept("useful", Some(decision)).await.unwrap());
        assert!(!kept("useful", Some(decision)).await.unwrap());
        // A different reason or decision is a change; so is a different state.
        assert!(kept("really useful", Some(decision)).await.unwrap());
        assert!(kept("really useful", None).await.unwrap());
        assert!(
            w.db.set_specialty_state(s.id, State::Dropped, "really useful", None)
                .await
                .unwrap()
        );
        assert!(
            !w.db
                .set_specialty_state(9999, State::Kept, "", None)
                .await
                .unwrap()
        );
        let row = &w.db.specialties_by_task(w.task).await.unwrap()[0];
        assert_eq!(
            (row.state, row.reason.as_str()),
            (State::Dropped, "really useful")
        );
        w.finish().await;
    }

    #[tokio::test]
    async fn a_decision_finds_what_it_asks_about() {
        let w = world("spec-decision").await;
        let (a, b) = (
            w.create("A", Kind::Starling).await,
            w.create("B", Kind::Song).await,
        );
        let decision: i64 = sqlx::query_scalar(
            "INSERT INTO decisions(project_id, title, created_at, updated_at) VALUES (?, 'd', 0, 0) RETURNING id",
        )
        .bind(w.project)
        .fetch_one(&w.db.pool)
        .await
        .unwrap();
        w.db.set_specialty_state(a.id, State::Temporary, "asked", Some(decision))
            .await
            .unwrap();
        let found = w.db.specialties_by_decision(decision).await.unwrap();
        assert_eq!(found.iter().map(|s| s.id).collect::<Vec<_>>(), [a.id]);
        assert_ne!(found[0].id, b.id);
        // The decision going away leaves the specialty, with no decision.
        sqlx::query("DELETE FROM decisions WHERE id = ?")
            .bind(decision)
            .execute(&w.db.pool)
            .await
            .unwrap();
        assert!(
            w.db.specialties_by_decision(decision)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            w.db.specialties_by_task(w.task).await.unwrap()[0].decision_id,
            None
        );
        w.finish().await;
    }

    #[tokio::test]
    async fn ended_temporary_are_the_temporary_ones_of_finished_pieces() {
        let w = world("spec-ended").await;
        let running = w.create("Running", Kind::Starling).await;
        let done_piece = task(&w.db, w.project, "Done").await;
        let cancelled_piece = task(&w.db, w.project, "Cancelled").await;
        let blocked_piece = task(&w.db, w.project, "Blocked").await;
        let mut ended = Vec::new();
        for (piece, state) in [
            (done_piece, "done"),
            (cancelled_piece, "cancelled"),
            (blocked_piece, "blocked"),
        ] {
            sqlx::query("UPDATE tasks SET state = ? WHERE id = ?")
                .bind(state)
                .bind(piece)
                .execute(&w.db.pool)
                .await
                .unwrap();
            let made =
                w.db.create_specialty(NewCustom {
                    task_id: piece,
                    ..w.new_custom(state, Kind::Song)
                })
                .await
                .unwrap();
            ended.push(made);
        }
        // A kept one of a done piece is no longer temporary.
        let kept =
            w.db.create_specialty(NewCustom {
                task_id: done_piece,
                ..w.new_custom("Kept", Kind::Starling)
            })
            .await
            .unwrap();
        w.db.set_specialty_state(kept.id, State::Kept, "", None)
            .await
            .unwrap();
        let found: Vec<String> =
            w.db.ended_temporary_specialties()
                .await
                .unwrap()
                .into_iter()
                .map(|s| s.key)
                .collect();
        assert_eq!(found, ["done", "cancelled"]);
        assert!(!found.contains(&running.key));
        w.finish().await;
    }

    #[tokio::test]
    async fn deleting_the_project_or_the_piece_takes_its_specialties() {
        let w = world("spec-cascade").await;
        let other_piece = task(&w.db, w.project, "Other").await;
        w.create("Mine", Kind::Starling).await;
        w.db.create_specialty(NewCustom {
            task_id: other_piece,
            ..w.new_custom("Theirs", Kind::Song)
        })
        .await
        .unwrap();
        let count = || async {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM custom_specialties")
                .fetch_one(&w.db.pool)
                .await
                .unwrap()
        };
        sqlx::query("DELETE FROM tasks WHERE id = ?")
            .bind(other_piece)
            .execute(&w.db.pool)
            .await
            .unwrap();
        assert_eq!(count().await, 1);
        sqlx::query("DELETE FROM projects WHERE id = ?")
            .bind(w.project)
            .execute(&w.db.pool)
            .await
            .unwrap();
        assert_eq!(count().await, 0);
        w.finish().await;
    }

    #[tokio::test]
    async fn the_departments_view_shows_temporary_and_kept_rows_with_their_state() {
        let w = world("spec-view").await;
        let temporary = w.create("Loom", Kind::Starling).await;
        let kept = w.create("Weave", Kind::Song).await;
        let dropped = w.create("Gone", Kind::Starling).await;
        w.db.set_specialty_state(kept.id, State::Kept, "", None)
            .await
            .unwrap();
        w.db.set_specialty_state(dropped.id, State::Dropped, "", None)
            .await
            .unwrap();
        let eng = engineering(&w).await;
        let permanent = eng
            .specialties
            .iter()
            .filter(|s| s.state == crate::departments::PERMANENT)
            .count();
        assert_eq!(permanent, 7);
        // Permanent first, then the custom ones as they were made.
        let custom: Vec<_> = eng.specialties[permanent..]
            .iter()
            .map(|s| (s.key.as_str(), s.state.as_str(), s.kind.as_str(), s.task_id))
            .collect();
        assert_eq!(
            custom,
            [
                ("loom", "temporary", "starling", Some(w.task)),
                ("weave", "kept", "song", Some(w.task))
            ]
        );
        assert_eq!(
            eng.specialties[permanent].description,
            temporary.description
        );
        assert_eq!(eng.specialties[permanent].decision_id, None);
        // A house specialty carries no extras.
        let house = &eng.specialties[0];
        assert_eq!(
            (
                house.state.as_str(),
                house.kind.as_str(),
                house.description.as_str(),
                house.task_id
            ),
            ("permanent", "starling", "", None)
        );
        // Another department of the project sees none of them.
        let other = w.db.departments(w.project, None).await.unwrap();
        assert!(other.iter().filter(|d| d.key != "engineering").all(|d| {
            d.specialties
                .iter()
                .all(|s| s.state == crate::departments::PERMANENT)
        }));
        w.finish().await;
    }

    #[tokio::test]
    async fn only_the_projects_own_specialties_show_in_its_view() {
        let w = world("spec-view-project").await;
        w.create("Loom", Kind::Starling).await;
        let other: i64 = sqlx::query_scalar(
            "INSERT INTO projects(name, created_at, updated_at) VALUES ('Q', 0, 0) RETURNING id",
        )
        .fetch_one(&w.db.pool)
        .await
        .unwrap();
        let theirs = w.db.departments(other, None).await.unwrap();
        assert!(
            theirs
                .iter()
                .flat_map(|d| &d.specialties)
                .all(|s| s.state == crate::departments::PERMANENT)
        );
        let house = w.db.house_departments().await.unwrap();
        assert!(
            house
                .iter()
                .flat_map(|d| &d.specialties)
                .all(|s| s.state == crate::departments::PERMANENT)
        );
        w.finish().await;
    }

    #[tokio::test]
    async fn the_assignable_helper_excludes_temporary_dropped_and_song_rows() {
        let w = world("spec-assignable").await;
        w.create("Temporary starling", Kind::Starling).await;
        let kept_starling = w.create("Kept starling", Kind::Starling).await;
        let kept_song = w.create("Kept song", Kind::Song).await;
        let dropped = w.create("Dropped starling", Kind::Starling).await;
        for (s, state) in [
            (&kept_starling, State::Kept),
            (&kept_song, State::Kept),
            (&dropped, State::Dropped),
        ] {
            w.db.set_specialty_state(s.id, state, "", None)
                .await
                .unwrap();
        }
        let eng = engineering(&w).await;
        let keys: Vec<&str> = assignable(&eng).iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys.len(), 8);
        assert_eq!(keys.last(), Some(&"kept_starling"));
        for out in ["temporary_starling", "kept_song", "dropped_starling"] {
            assert!(!keys.contains(&out), "{out}");
        }
        w.finish().await;
    }

    #[tokio::test]
    async fn the_heads_line_names_permanent_and_kept_starlings_only() {
        let w = world("spec-prompt-line").await;
        w.create("Temporary starling", Kind::Starling).await;
        let kept = w.create("Kept starling", Kind::Starling).await;
        let song = w.create("Kept song", Kind::Song).await;
        for s in [&kept, &song] {
            w.db.set_specialty_state(s.id, State::Kept, "", None)
                .await
                .unwrap();
        }
        let line = crate::departments::prompt_line(&engineering(&w).await, &[]);
        assert!(
            line.contains("Optimisation (fast and frugal), Kept starling"),
            "{line}"
        );
        assert!(
            !line.contains("Temporary starling") && !line.contains("Kept song"),
            "{line}"
        );
        w.finish().await;
    }
}
