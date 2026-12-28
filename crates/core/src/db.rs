//! The database (migrations/0001_schema.sql). Only the core opens it (record 0001). Access goes through store
//! traits, so the engine behind them can change without touching the API (record 0004, W2).

use std::future::Future;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{SqliteConnection, SqlitePool};

use crate::caps::{CapRule, NewEvent, UsageEvent};

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Now, in UTC milliseconds since the Unix epoch: the unit of every time in the database.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Open (or create) the database and bring it up to date.
pub async fn open(path: &Path) -> Result<SqlitePool, sqlx::Error> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(30));
    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await?;
    if let Some(dir) = path.parent() {
        backup_before_migrations(&pool, &dir.join("backups")).await?;
    }
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

/// How many copies made before a migration are kept; older ones are removed.
const BACKUPS_KEPT: usize = 5;
/// How many daily copies are kept: a week.
const DAILY_KEPT: usize = 7;

/// Copy the database to `dir` when it has data and a migration is about to change it, so an update that goes
/// wrong never costs the owner their history. A new, empty database is not copied. Returns the copy's path.
pub async fn backup_before_migrations(
    pool: &SqlitePool,
    dir: &Path,
) -> Result<Option<std::path::PathBuf>, sqlx::Error> {
    let has_table: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations')",
    )
    .fetch_one(pool)
    .await?;
    if !has_table {
        return Ok(None);
    }
    let applied: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success = 1")
            .fetch_all(pool)
            .await?;
    if applied.is_empty() {
        return Ok(None);
    }
    let Some(next) = MIGRATOR
        .iter()
        .map(|m| m.version)
        .filter(|v| !applied.contains(v))
        .max()
    else {
        return Ok(None);
    };
    let file = copy_to(pool, dir, &format!("before-{next:04}")).await?;
    prune_backups(dir, "-before-", BACKUPS_KEPT);
    Ok(Some(file))
}

/// One copy a day: when the newest daily copy in `dir` is a day old or there is none, make another and keep a week.
pub async fn backup_daily(
    pool: &SqlitePool,
    dir: &Path,
) -> Result<Option<std::path::PathBuf>, sqlx::Error> {
    let day = Duration::from_secs(24 * 3600);
    let newest = copies(dir, "-daily.db").pop();
    let fresh = newest
        .and_then(|p| p.metadata().ok())
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < day);
    if fresh {
        return Ok(None);
    }
    let file = copy_to(pool, dir, "daily").await?;
    prune_backups(dir, "-daily.db", DAILY_KEPT);
    Ok(Some(file))
}

/// A consistent copy of the database in `dir`, named after the local time and `what`.
async fn copy_to(
    pool: &SqlitePool,
    dir: &Path,
    what: &str,
) -> Result<std::path::PathBuf, sqlx::Error> {
    std::fs::create_dir_all(dir).map_err(sqlx::Error::Io)?;
    let stamp = jiff::Timestamp::now()
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .strftime("%Y%m%d-%H%M%S");
    let file = dir.join(format!("murmuria-{stamp}-{what}.db"));
    copy(pool, &file).await?;
    Ok(file)
}

/// A consistent copy of the database in a new file.
pub async fn copy(pool: &SqlitePool, file: &Path) -> Result<(), sqlx::Error> {
    // `VACUUM INTO` writes a consistent copy even while the database is in WAL mode.
    sqlx::query("VACUUM INTO ?")
        .bind(file.to_string_lossy().to_string())
        .execute(pool)
        .await?;
    Ok(())
}

/// The copies in `dir` whose name contains `kind`, oldest first (their names sort by time).
fn copies(dir: &Path, kind: &str) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut copies: Vec<std::path::PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.starts_with("murmuria-") && n.ends_with(".db") && n.contains(kind)
            })
        })
        .collect();
    copies.sort();
    copies
}

/// Keep the `keep` newest copies of one kind in `dir` and remove the older ones of that kind.
fn prune_backups(dir: &Path, kind: &str, keep: usize) {
    let copies = copies(dir, kind);
    let extra = copies.len().saturating_sub(keep);
    for old in copies.into_iter().take(extra) {
        let _ = std::fs::remove_file(old);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Project {
    pub id: i64,
    pub name: String,
    pub description: String,
    /// The local folder. Local data: the API serves it only on this machine and it never reaches a repository.
    pub folder: Option<String>,
    pub autorun: bool,
    /// Archived projects keep their history but leave the active lists.
    pub archived: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct NewProject {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub folder: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Window {
    #[default]
    Weekly,
    FiveHour,
}

impl Window {
    pub fn as_str(self) -> &'static str {
        match self {
            Window::Weekly => "weekly",
            Window::FiveHour => "five_hour",
        }
    }
}

/// What one agent call cost and when it started: the source of usage.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Spend {
    pub project_id: i64,
    pub started_at: i64,
    pub cost_usd: f64,
    /// What was really charged.
    pub paid_usd: f64,
}

/// How much of the plan a window has used, as its provider last said it.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PlanWindow {
    pub provider: String,
    /// The window as [`Window::as_str`] writes it.
    pub usage_window: String,
    pub used_pct: f64,
    pub resets_at: i64,
    pub seen_at: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct NewCap {
    #[serde(default)]
    pub project_id: Option<i64>,
    #[serde(default)]
    pub window: Window,
    pub pct: f64,
    #[serde(default)]
    pub may_exceed_global: bool,
    #[serde(default)]
    pub starts_at: Option<i64>,
    #[serde(default)]
    pub ends_at: Option<i64>,
    #[serde(default)]
    pub ends_on_event: Option<String>,
    #[serde(default)]
    pub reason: String,
}

pub trait ProjectStore: Clone + Send + Sync + 'static {
    fn projects(&self) -> impl Future<Output = Result<Vec<Project>, sqlx::Error>> + Send;
    fn project(&self, id: i64)
    -> impl Future<Output = Result<Option<Project>, sqlx::Error>> + Send;
    /// Err with a database UNIQUE violation when the name is taken.
    fn create_project(
        &self,
        new: NewProject,
    ) -> impl Future<Output = Result<Project, sqlx::Error>> + Send;
}

pub trait CapStore: Clone + Send + Sync + 'static {
    /// Every cap rule of one window; the caller picks the ones that apply.
    fn caps(
        &self,
        window: Window,
    ) -> impl Future<Output = Result<Vec<CapRule>, sqlx::Error>> + Send;
    fn usage_events(&self) -> impl Future<Output = Result<Vec<UsageEvent>, sqlx::Error>> + Send;
    /// What every agent call (tasks and the lead's chat, all projects) cost since a time.
    fn spend_since(
        &self,
        since: i64,
    ) -> impl Future<Output = Result<Vec<Spend>, sqlx::Error>> + Send;
    /// What was really charged since a time, in every project (`crate::money`).
    fn paid_since(&self, since: i64) -> impl Future<Output = Result<f64, sqlx::Error>> + Send;
    /// How much of its plan each provider last said it has used.
    fn plan_windows(&self) -> impl Future<Output = Result<Vec<PlanWindow>, sqlx::Error>> + Send;
    /// Keep what a provider just said of its plan's windows; an older reading never replaces a newer one.
    fn see_plan(&self, seen: &[PlanWindow])
    -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    fn add_cap(&self, cap: NewCap) -> impl Future<Output = Result<i64, sqlx::Error>> + Send;
    /// Keep an event; its id, or None when the same event (name, provider, window, time) is already kept.
    fn record_usage_event(
        &self,
        event: NewEvent,
    ) -> impl Future<Output = Result<Option<i64>, sqlx::Error>> + Send;
}

#[derive(Clone)]
pub struct Sqlite {
    pub pool: SqlitePool,
}

impl ProjectStore for Sqlite {
    async fn projects(&self) -> Result<Vec<Project>, sqlx::Error> {
        sqlx::query_as("SELECT * FROM projects ORDER BY name COLLATE NOCASE")
            .fetch_all(&self.pool)
            .await
    }

    async fn project(&self, id: i64) -> Result<Option<Project>, sqlx::Error> {
        sqlx::query_as("SELECT * FROM projects WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
    }

    async fn create_project(&self, new: NewProject) -> Result<Project, sqlx::Error> {
        let now = now_ms();
        sqlx::query_as(
            "INSERT INTO projects(name, description, folder, created_at, updated_at) VALUES (?, ?, ?, ?, ?) RETURNING *",
        )
        .bind(new.name.trim())
        .bind(new.description.trim())
        .bind(new.folder)
        .bind(now)
        .bind(now)
        .fetch_one(&self.pool)
        .await
    }
}

impl CapStore for Sqlite {
    async fn caps(&self, window: Window) -> Result<Vec<CapRule>, sqlx::Error> {
        sqlx::query_as(
            "SELECT id, project_id, pct, may_exceed_global, starts_at, ends_at, ends_on_event FROM usage_caps WHERE usage_window = ?",
        )
        .bind(window.as_str())
        .fetch_all(&self.pool)
        .await
    }

    async fn usage_events(&self) -> Result<Vec<UsageEvent>, sqlx::Error> {
        sqlx::query_as(
            "SELECT name, at, provider, \"window\", source, evidence FROM usage_events ORDER BY at, id",
        )
            .fetch_all(&self.pool)
            .await
    }

    async fn spend_since(&self, since: i64) -> Result<Vec<Spend>, sqlx::Error> {
        sqlx::query_as(
            "SELECT project_id, started_at, cost_usd, paid_usd FROM runs WHERE started_at > ? AND cost_usd > 0",
        )
        .bind(since)
        .fetch_all(&self.pool)
        .await
    }

    async fn paid_since(&self, since: i64) -> Result<f64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT TOTAL(paid_usd) FROM runs WHERE started_at >= ? AND paid_usd > 0",
        )
        .bind(since)
        .fetch_one(&self.pool)
        .await
    }

    async fn plan_windows(&self) -> Result<Vec<PlanWindow>, sqlx::Error> {
        sqlx::query_as("SELECT * FROM plan_windows")
            .fetch_all(&self.pool)
            .await
    }

    async fn see_plan(&self, seen: &[PlanWindow]) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        for w in seen {
            sqlx::query(
                "INSERT INTO plan_windows(provider, usage_window, used_pct, resets_at, seen_at) VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT(provider, usage_window) DO UPDATE SET used_pct = excluded.used_pct,
                   resets_at = excluded.resets_at, seen_at = excluded.seen_at
                 WHERE excluded.seen_at >= plan_windows.seen_at",
            )
            .bind(&w.provider)
            .bind(&w.usage_window)
            .bind(w.used_pct)
            .bind(w.resets_at)
            .bind(w.seen_at)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await
    }

    async fn add_cap(&self, cap: NewCap) -> Result<i64, sqlx::Error> {
        let now = now_ms();
        sqlx::query_scalar(
            "INSERT INTO usage_caps(project_id, usage_window, pct, may_exceed_global, starts_at, ends_at, ends_on_event, reason, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(cap.project_id)
        .bind(cap.window.as_str())
        .bind(cap.pct)
        .bind(cap.may_exceed_global)
        .bind(cap.starts_at.unwrap_or(now))
        .bind(cap.ends_at)
        .bind(cap.ends_on_event.filter(|e| !e.trim().is_empty()))
        .bind(cap.reason)
        .bind(now)
        .fetch_one(&self.pool)
        .await
    }

    async fn record_usage_event(&self, event: NewEvent) -> Result<Option<i64>, sqlx::Error> {
        insert_usage_event(&mut *self.pool.acquire().await?, event).await
    }
}

/// Store a usage event and return its id, or None when it was stored already. Takes a connection so a store can call
/// it inside its own transaction.
pub(crate) async fn insert_usage_event(
    conn: &mut SqliteConnection,
    event: NewEvent,
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO usage_events(name, at, provider, \"window\", source, evidence) \
         VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(event.name)
    .bind(event.at)
    .bind(event.provider)
    .bind(event.window)
    .bind(event.source)
    .bind(event.evidence)
    .fetch_optional(conn)
    .await
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// How long a run may take to lock its folder: a younger one is left alone.
    const JUST_MADE: Duration = Duration::from_secs(60);

    /// The folder of this run of the tests, locked while the run lives. Windows does not delete a database that is
    /// still open when its test ends, so what a run leaves is deleted by the runs after it.
    fn run_dir() -> &'static Path {
        static RUN: std::sync::OnceLock<(std::path::PathBuf, std::fs::File)> =
            std::sync::OnceLock::new();
        let (dir, _) = RUN.get_or_init(|| {
            let all = std::env::temp_dir().join("mu-core");
            let dir = all.join(format!("{}-{}", std::process::id(), now_ms()));
            std::fs::create_dir_all(&dir).expect("temp dir");
            let lock = std::fs::File::create(dir.join("lock")).expect("lock");
            lock.lock().expect("lock");
            std::thread::spawn(move || delete_ended(&all, JUST_MADE));
            (dir, lock)
        });
        dir
    }

    /// Delete the folders of the runs that ended: nobody holds their lock.
    fn delete_ended(all: &Path, just_made: Duration) {
        for run in std::fs::read_dir(all).into_iter().flatten().flatten() {
            let dir = run.path();
            let old = |p: &Path| {
                p.metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t.elapsed().is_ok_and(|e| e >= just_made))
            };
            let lock = dir.join("lock");
            let ended = match std::fs::File::open(&lock) {
                Ok(f) => old(&lock) && f.try_lock().is_ok(),
                // One whose deletion did not end may have lost its lock already.
                Err(_) => !lock.exists() && old(&dir),
            };
            if ended {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }

    pub fn temp_dir(tag: &str) -> std::path::PathBuf {
        static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = run_dir().join(format!("{tag}-{n}"));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn a_run_deletes_what_ended_runs_left_and_nothing_else() {
        let all = temp_dir("ended-runs");
        for run in ["alive", "ended", "half-deleted"] {
            std::fs::create_dir_all(all.join(run).join("project")).unwrap();
        }
        let alive = std::fs::File::create(all.join("alive").join("lock")).unwrap();
        alive.lock().unwrap();
        std::fs::File::create(all.join("ended").join("lock")).unwrap();
        delete_ended(&all, Duration::from_secs(3600));
        assert!(all.join("ended").exists(), "it may be about to lock it");
        delete_ended(&all, Duration::ZERO);
        let left: Vec<_> = std::fs::read_dir(&all)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["alive"]);
    }

    /// An empty database with every migration, made once per run. Tests copy it: going through every migration in
    /// each of them was most of what they cost.
    static EMPTY: tokio::sync::OnceCell<Vec<u8>> = tokio::sync::OnceCell::const_new();

    async fn empty() -> &'static [u8] {
        EMPTY
            .get_or_init(|| async {
                let dir = temp_dir("empty");
                let path = dir.join("murmuria.db");
                // Closing the last connection leaves the whole database in its one file.
                open(&path).await.expect("open").close().await;
                let whole = std::fs::read(&path).expect("read");
                let _ = std::fs::remove_dir_all(&dir);
                whole
            })
            .await
    }

    pub async fn store(tag: &str) -> (Sqlite, std::path::PathBuf) {
        let dir = temp_dir(tag);
        std::fs::write(dir.join("murmuria.db"), empty().await).expect("copy");
        (
            Sqlite {
                pool: open(&dir.join("murmuria.db")).await.expect("open"),
            },
            dir,
        )
    }

    /// A database as it was before migration 0009, with a task waiting for the owner's answer the old way.
    #[tokio::test]
    async fn migration_0009_turns_waiting_questions_into_blocking_decisions() {
        let dir = temp_dir("migrate-0009");
        let options = SqliteConnectOptions::new()
            .filename(dir.join("old.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        for sql in [
            include_str!("../migrations/0001_schema.sql"),
            include_str!("../migrations/0002_lead_and_backlog.sql"),
            include_str!("../migrations/0003_pipeline_and_decision_rounds.sql"),
            include_str!("../migrations/0004_runs_by_time.sql"),
            include_str!("../migrations/0005_architect_plan.sql"),
            include_str!("../migrations/0006_people_and_modes.sql"),
            include_str!("../migrations/0007_team_roles.sql"),
            include_str!("../migrations/0008_backlog_comments.sql"),
        ] {
            sqlx::raw_sql(sql).execute(&pool).await.unwrap();
        }
        let question = "¿Copio la nota a private/docs?\n\nLínea dos | con barra.";
        sqlx::raw_sql(
            "INSERT INTO projects(id, name, created_at, updated_at) VALUES (1, 'Murmuria', 0, 0);
             INSERT INTO tasks(id, project_id, title, state, stage, created_at, updated_at, state_changed_at)
               VALUES (2, 1, 'Carpeta target', 'todo', 'queued', 0, 0, 0),
                      (3, 1, 'Ramas', 'todo', 'queued', 0, 0, 0),
                      (4, 1, 'Otra', 'done', 'done', 0, 0, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE tasks SET state = 'waiting_user', stage = 'waiting', waiting_for = ? WHERE id IN (2, 3)",
        )
        .bind(question)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::raw_sql(include_str!(
            "../migrations/0009_task_questions_as_decisions.sql"
        ))
        .execute(&pool)
        .await
        .unwrap();

        let tasks: Vec<(i64, String, String, String, Option<i64>)> = sqlx::query_as(
            "SELECT id, state, stage, waiting_for, blocked_by_decision FROM tasks ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            tasks[2],
            (4, "done".into(), "done".into(), String::new(), None)
        );
        for (id, state, stage, waiting_for, by) in &tasks[..2] {
            assert_eq!(
                (state.as_str(), stage.as_str(), waiting_for.as_str()),
                ("blocked", "blocked", "")
            );
            let d: (String, String, String, String, String, String, i64) = sqlx::query_as(
                "SELECT d.title, d.context, d.weight, d.state, d.asked_by, g.title,
                        (SELECT count(*) FROM decision_options o WHERE o.decision_id = d.id)
                 FROM decisions d JOIN decision_groups g ON g.id = d.group_id WHERE d.id = ?",
            )
            .bind(by.expect("linked to its decision"))
            .fetch_one(&pool)
            .await
            .unwrap();
            let title = if *id == 2 { "Carpeta target" } else { "Ramas" };
            assert_eq!(
                d.0, "¿Copio la nota a private/docs?",
                "the question's first line, marker taken off"
            );
            assert_eq!(d.1, question, "the question's text is kept whole");
            assert_eq!(
                (d.2.as_str(), d.3.as_str(), d.4.as_str()),
                ("blocking", "pending", "builder")
            );
            assert_eq!(d.5, title, "a group named after the task");
            assert_eq!(d.6, 0, "the owner answers in words");
        }
        assert_ne!(tasks[0].4, tasks[1].4, "one decision per task");
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A database as it was before migration 0014: entries in every state and a decision keep everything.
    #[tokio::test]
    async fn migration_0014_keeps_entries_and_decisions_as_they_were() {
        let dir = temp_dir("migrate-0014");
        let options = SqliteConnectOptions::new()
            .filename(dir.join("old.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        for sql in [
            include_str!("../migrations/0001_schema.sql"),
            include_str!("../migrations/0002_lead_and_backlog.sql"),
            include_str!("../migrations/0003_pipeline_and_decision_rounds.sql"),
            include_str!("../migrations/0004_runs_by_time.sql"),
            include_str!("../migrations/0005_architect_plan.sql"),
            include_str!("../migrations/0006_people_and_modes.sql"),
            include_str!("../migrations/0007_team_roles.sql"),
            include_str!("../migrations/0008_backlog_comments.sql"),
            include_str!("../migrations/0009_task_questions_as_decisions.sql"),
            include_str!("../migrations/0010_run_effort.sql"),
            include_str!("../migrations/0011_decision_questions.sql"),
            include_str!("../migrations/0012_docs.sql"),
            include_str!("../migrations/0013_run_outcome.sql"),
        ] {
            sqlx::raw_sql(sql).execute(&pool).await.unwrap();
        }
        sqlx::raw_sql(
            "INSERT INTO projects(id, name, created_at, updated_at) VALUES (1, 'Murmuria', 0, 0);
             INSERT INTO backlog(id, project_id, kind, title, state, author, created_at, updated_at)
               VALUES (1, 1, 'idea', 'A', 'proposed', 'builder', 0, 5), (2, 1, 'bug', 'B', 'open', 'user', 0, 6),
                      (3, 1, 'feature', 'C', 'dropped', 'lead', 0, 7);
             INSERT INTO backlog_comments(backlog_id, body, author, created_at) VALUES (1, 'why', 'user', 1);
             INSERT INTO decisions(id, project_id, title, created_at, updated_at) VALUES (1, 1, 'D', 0, 0);
             INSERT INTO decision_options(decision_id, label) VALUES (1, 'X'), (1, 'Y');",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::raw_sql(include_str!("../migrations/0014_backlog_decisions.sql"))
            .execute(&pool)
            .await
            .unwrap();
        let entries: Vec<(i64, String, i64)> =
            sqlx::query_as("SELECT id, state, updated_at FROM backlog ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            entries,
            [
                (1, "proposed".into(), 5),
                (2, "open".into(), 6),
                (3, "dropped".into(), 7)
            ]
        );
        let comments: i64 = sqlx::query_scalar("SELECT count(*) FROM backlog_comments")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(comments, 1);
        let decision: (String, Option<i64>) =
            sqlx::query_as("SELECT title, backlog_id FROM decisions WHERE id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(decision, ("D".into(), None));
        let effects: Vec<String> =
            sqlx::query_scalar("SELECT effect FROM decision_options ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(effects, ["", ""]);
        assert!(
            sqlx::query("UPDATE decision_options SET effect = 'done'")
                .execute(&pool)
                .await
                .is_err(),
            "only the known effects"
        );
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A database as it was before migration 0019: tasks with the old labels and stages switched off by settings.
    #[tokio::test]
    async fn migration_0019_maps_old_labels_and_turns_stage_switches_into_departments() {
        let dir = temp_dir("migrate-0019");
        let options = SqliteConnectOptions::new()
            .filename(dir.join("old.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        for m in MIGRATOR.iter().filter(|m| m.version < 19) {
            sqlx::raw_sql(m.sql.as_ref()).execute(&pool).await.unwrap();
        }
        sqlx::raw_sql(
            "INSERT INTO projects(id, name, created_at, updated_at) VALUES (1, 'A', 0, 0), (2, 'B', 0, 0), (3, 'C', 0, 0);
             INSERT INTO tasks(id, project_id, title, domain, created_at, updated_at, state_changed_at)
               VALUES (1, 1, 'a', 'frontend', 0, 0, 0), (2, 1, 'b', 'data', 0, 0, 0), (3, 1, 'c', 'art', 0, 0, 0),
                      (4, 1, 'd', 'direction', 0, 0, 0), (5, 1, 'e', 'marketing', 0, 0, 0), (6, 1, 'f', '', 0, 0, 0),
                      (7, 1, 'g', 'architecture', 0, 0, 0), (8, 1, 'h', 'quality', 0, 0, 0);
             INSERT INTO settings(project_id, key, value, updated_at) VALUES
               (NULL, 'final_reviewer.enabled', 'false', 0),
               (1, 'product_head.enabled', 'false', 0),
               (2, 'final_reviewer.enabled', 'true', 0),
               (3, 'coach.enabled', 'false', 0),
               (NULL, 'architect.enabled', 'false', 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::raw_sql(include_str!("../migrations/0019_departments.sql"))
            .execute(&pool)
            .await
            .unwrap();
        let departments: Vec<String> =
            sqlx::query_scalar("SELECT department FROM tasks ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            departments,
            [
                "engineering",
                "engineering",
                "art",
                "direction",
                "",
                "",
                "engineering",
                "quality"
            ]
        );
        let off: Vec<(i64, String, String, i64)> = sqlx::query_as(
            "SELECT a.project_id, d.key, a.changed_by, a.active FROM department_activations a
             JOIN departments d ON d.id = a.department_id WHERE a.request = 0 ORDER BY a.project_id, d.key",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            off,
            [
                (1, "product".into(), "owner".into(), 0),
                (1, "quality".into(), "owner".into(), 0),
                (3, "improvement".into(), "owner".into(), 0),
                (3, "quality".into(), "owner".into(), 0),
            ],
            "project 2 keeps the final review on with its own value"
        );
        let left: Vec<String> = sqlx::query_scalar("SELECT key FROM settings ORDER BY key")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(left, ["architect.enabled"]);
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A database as it was before migration 0024: lessons without a department, the three fixed stages' settings
    /// and the old role names in the history.
    #[tokio::test]
    async fn migration_0024_gives_lessons_a_department_and_renames_roles_and_settings() {
        let dir = temp_dir("migrate-0024");
        let options = SqliteConnectOptions::new()
            .filename(dir.join("old.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        for m in MIGRATOR.iter().filter(|m| m.version < 24) {
            sqlx::raw_sql(m.sql.as_ref()).execute(&pool).await.unwrap();
        }
        sqlx::raw_sql(
            "INSERT INTO projects(id, name, created_at, updated_at) VALUES (1, 'A', 0, 0);
             INSERT INTO tasks(id, project_id, title, department, brief, created_at, updated_at, state_changed_at)
               VALUES (1, 1, 'a', 'uiux', 'old brief', 0, 0, 0), (2, 1, 'b', '', '', 0, 0, 0);
             INSERT INTO team_memory(id, project_id, text, source_task, created_at, active)
               VALUES (1, 1, 'from a uiux task', 1, 0, 1), (2, 1, 'from a task with none', 2, 0, 0),
                      (3, 1, 'from nowhere', NULL, 0, 1);
             INSERT INTO settings(project_id, key, value, updated_at) VALUES
               (NULL, 'builder.model', '\"opus\"', 0), (1, 'builder.effort', '\"high\"', 0),
               (NULL, 'tools.architect_may_choose', 'true', 0), (NULL, 'architect.model', '\"opus\"', 0),
               (1, 'briefer.effort', '\"low\"', 0), (NULL, 'product_head.enabled', 'false', 0),
               (NULL, 'coach.model', '\"sonnet\"', 0);
             INSERT INTO runs(project_id, role, provider, model, ok, started_at) VALUES
               (1, 'builder', 'claude', 'm', 1, 0), (1, 'architect', 'claude', 'm', 1, 0),
               (1, 'briefer', 'claude', 'm', 1, 0), (1, 'product_head', 'claude', 'm', 1, 0),
               (1, 'reviewer', 'claude', 'm', 1, 0);
             INSERT INTO decisions(id, project_id, title, asked_by, created_at, updated_at) VALUES
               (1, 1, 'q1', 'builder', 0, 0), (2, 1, 'q2', 'architect', 0, 0), (3, 1, 'q3', 'lead', 0, 0);
             INSERT INTO docs(project_id, kind, title, author, created_at, updated_at) VALUES
               (1, 'report', 'r1', 'builder', 0, 0), (1, 'report', 'r2', 'product_head', 0, 0);
             INSERT INTO messages(project_id, author, body, created_at) VALUES
               (1, 'lead', 'question|1|1|builder|Which?', 0), (1, 'lead', 'report|1|2|architect|Done', 0),
               (1, 'lead', 'question|1|3|briefer|Which?', 0), (1, 'lead', 'The |builder| is a word', 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let migration = MIGRATOR
            .iter()
            .find(|m| m.version == 24)
            .expect("migration 0024");
        sqlx::raw_sql(migration.sql.as_ref())
            .execute(&pool)
            .await
            .unwrap();

        let lessons: Vec<(i64, String, i64)> =
            sqlx::query_as("SELECT id, department, active FROM team_memory ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            lessons,
            [
                (1, "uiux".into(), 1),
                (2, "engineering".into(), 0),
                (3, "engineering".into(), 1)
            ],
            "a lesson takes its task's department, else engineering, and keeps its switch"
        );
        let settings: Vec<String> = sqlx::query_scalar("SELECT key FROM settings ORDER BY key")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(
            settings,
            [
                "coach.model",
                "starling.effort",
                "starling.model",
                "tools.heads_may_choose"
            ]
        );
        let kept: String =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'starling.model'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(kept, "\"opus\"");
        let one = |sql: &'static str| {
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, String>(sql)
                    .fetch_all(&pool)
                    .await
                    .unwrap()
            }
        };
        assert_eq!(
            one("SELECT role FROM runs ORDER BY id").await,
            ["starling", "head", "head", "head", "reviewer"]
        );
        assert_eq!(
            one("SELECT asked_by FROM decisions ORDER BY id").await,
            ["starling", "head", "lead"]
        );
        assert_eq!(
            one("SELECT author FROM docs ORDER BY id").await,
            ["starling", "head"]
        );
        assert_eq!(
            one("SELECT body FROM messages ORDER BY id").await,
            [
                "question|1|1|starling|Which?",
                "report|1|2|head|Done",
                "question|1|3|head|Which?",
                "The |builder| is a word"
            ],
            "only the who-part of a question or a report is renamed"
        );
        let columns: Vec<String> =
            sqlx::query_scalar("SELECT name FROM pragma_table_info('tasks')")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert!(!columns.iter().any(|c| c == "brief"), "the brief is gone");

        // The limits are in the database as well as in the code.
        let order = |extra: &str| {
            format!(
                "INSERT INTO work_orders(task_id, piece_id, batch, position, specialty, starlings, formation, rounds, model,
                   effort, location, created_at) VALUES (2, 1, 1, 1, 'x', {extra})"
            )
        };
        for (what, values) in [
            ("four rounds", "1, 'solo', 4, 'sonnet', 'auto', 'remote', 0"),
            (
                "a solo with two starlings",
                "2, 'solo', 3, 'sonnet', 'auto', 'remote', 0",
            ),
            (
                "a debate with three",
                "3, 'debate', 3, 'sonnet', 'auto', 'remote', 0",
            ),
            ("a swarm", "1, 'swarm', 3, 'sonnet', 'auto', 'remote', 0"),
            (
                "an unknown effort",
                "1, 'solo', 3, 'sonnet', 'huge', 'remote', 0",
            ),
            (
                "an unknown place",
                "1, 'solo', 3, 'sonnet', 'auto', 'moon', 0",
            ),
        ] {
            assert!(
                sqlx::query(sqlx::AssertSqlSafe(order(values)))
                    .execute(&pool)
                    .await
                    .is_err(),
                "{what}"
            );
        }
        sqlx::query(sqlx::AssertSqlSafe(order(
            "1, 'solo', 3, 'sonnet', 'auto', 'remote', 0",
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert!(
            sqlx::query(sqlx::AssertSqlSafe(order(
                "2, 'chorus', 3, 'sonnet', 'auto', 'remote', 0"
            )))
            .execute(&pool)
            .await
            .is_err(),
            "the same position of the same batch twice"
        );
        for department in ["", "  ", "Has Space", "UPPER"] {
            assert!(
                sqlx::query("INSERT INTO team_memory(project_id, department, text, created_at) VALUES (1, ?, 't', 0)")
                    .bind(department)
                    .execute(&pool)
                    .await
                    .is_err(),
                "«{department}» is not a department"
            );
        }
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A database as it was before migration 0026: a work order, a finding and a decision option with an effect.
    #[tokio::test]
    async fn migration_0026_gives_orders_their_bar_and_keeps_what_was_there() {
        let dir = temp_dir("migrate-0026");
        let options = SqliteConnectOptions::new()
            .filename(dir.join("old.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        for m in MIGRATOR.iter().filter(|m| m.version < 26) {
            sqlx::raw_sql(m.sql.as_ref()).execute(&pool).await.unwrap();
        }
        sqlx::raw_sql(
            "INSERT INTO projects(id, name, created_at, updated_at) VALUES (1, 'A', 0, 0);
             INSERT INTO tasks(id, project_id, title, done_when, created_at, updated_at, state_changed_at)
               VALUES (1, 1, 'piece', '', 0, 0, 0), (2, 1, 'order', 'It prints the total', 0, 0, 0);
             INSERT INTO work_orders(task_id, piece_id, batch, position, specialty, starlings, formation, rounds, model,
               effort, location, created_at) VALUES (2, 1, 1, 1, 'implementation', 3, 'chorus', 2, 'sonnet', 'auto',
               'remote', 0);
             INSERT INTO findings(id, task_id, round, severity, text, created_at)
               VALUES (1, 2, 1, 'major', 'round to cents', 0);
             INSERT INTO decisions(id, project_id, title, created_at, updated_at) VALUES (1, 1, 'D', 0, 0);
             INSERT INTO decision_options(id, decision_id, label, summary, recommended, effect)
               VALUES (1, 1, 'Keep', 'keep it', 1, 'keep_work'), (2, 1, 'Drop', '', 0, 'drop_work');",
        )
        .execute(&pool)
        .await
        .unwrap();
        let migration = MIGRATOR
            .iter()
            .find(|m| m.version == 26)
            .expect("migration 0026");
        sqlx::raw_sql(migration.sql.as_ref())
            .execute(&pool)
            .await
            .unwrap();

        let order: (String, String, String, String, String, String, Option<i64>) = sqlx::query_as(
            "SELECT bar, parts, models, positions, legs, phase, kept_slot FROM work_orders WHERE task_id = 2",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            order,
            (
                "It prints the total".into(),
                "[]".into(),
                "[]".into(),
                "[]".into(),
                "[]".into(),
                String::new(),
                None
            ),
            "the bar is the order's done_when as it was"
        );
        let finding: (String, String, i64, String, String) = sqlx::query_as(
            "SELECT text, proof, unproven, basis, source FROM findings WHERE id = 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            finding,
            (
                "round to cents".into(),
                String::new(),
                0,
                String::new(),
                String::new()
            )
        );
        let options: Vec<(i64, String, String, i64, String)> = sqlx::query_as(
            "SELECT id, label, summary, recommended, effect FROM decision_options ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            options,
            [
                (1, "Keep".into(), "keep it".into(), 1, "keep_work".into()),
                (2, "Drop".into(), String::new(), 0, "drop_work".into())
            ]
        );
        sqlx::query("UPDATE decision_options SET effect = 'accept_order' WHERE id = 1")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE decision_options SET effect = 'drop_order' WHERE id = 2")
            .execute(&pool)
            .await
            .unwrap();
        // The limits are in the database as well as in the code.
        for (what, sql) in [
            (
                "an unknown effect",
                "UPDATE decision_options SET effect = 'done' WHERE id = 1",
            ),
            (
                "parts that are not a list",
                "UPDATE work_orders SET parts = '{}' WHERE task_id = 2",
            ),
            (
                "an unknown phase",
                "UPDATE work_orders SET phase = 'dancing' WHERE task_id = 2",
            ),
            (
                "an unknown verdict",
                "UPDATE work_orders SET verdict = 'maybe' WHERE task_id = 2",
            ),
            (
                "a fifth seat",
                "INSERT INTO order_members(task_id, slot, kind, model, first_model, created_at, updated_at)
                   VALUES (2, 5, 'candidate', 'sonnet', 'sonnet', 0, 0)",
            ),
            (
                "a third debate turn",
                "INSERT INTO order_members(task_id, slot, kind, model, first_model, turns, created_at, updated_at)
                   VALUES (2, 1, 'position', 'sonnet', 'sonnet', 3, 0, 0)",
            ),
            (
                "a member examining itself",
                "INSERT INTO member_exams(task_id, candidate, examiner, created_at) VALUES (2, 1, 1, 0)",
            ),
            (
                "an unknown finding source",
                "UPDATE findings SET source = 'owner' WHERE id = 1",
            ),
        ] {
            assert!(
                sqlx::query(sqlx::AssertSqlSafe(sql))
                    .execute(&pool)
                    .await
                    .is_err(),
                "{what}"
            );
        }
        sqlx::query(
            "INSERT INTO order_members(task_id, slot, kind, model, first_model, created_at, updated_at)
             VALUES (2, 1, 'candidate', 'sonnet', 'sonnet', 0, 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);

        // A new database gets it with the rest.
        let (db, dir) = store("fresh-0026").await;
        let tables: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table'
               AND name IN ('order_members', 'member_exams', 'member_faults')",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(tables, 3);
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Migration 0027: the reviewer's runs and findings become the head's review and the last reviewer's become
    /// Visto's, their settings go, and nothing else changes.
    #[tokio::test]
    async fn migration_0027_turns_the_reviewers_history_into_the_heads_review_and_vistos() {
        let dir = temp_dir("migrate-0027");
        let options = SqliteConnectOptions::new()
            .filename(dir.join("old.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        for m in MIGRATOR.iter().filter(|m| m.version < 27) {
            sqlx::raw_sql(m.sql.as_ref()).execute(&pool).await.unwrap();
        }
        sqlx::raw_sql(
            "INSERT INTO projects(id, name, created_at, updated_at) VALUES (1, 'A', 0, 0);
             INSERT INTO tasks(id, project_id, title, created_at, updated_at, state_changed_at)
               VALUES (1, 1, 'order', 0, 0, 0);
             INSERT INTO findings(id, task_id, round, severity, text, source, proof, created_at)
               VALUES (1, 1, 1, 'major', 'round to cents', 'reviewer', 'tip.cr:1', 0),
                      (2, 1, 1, 'minor', 'a leak', 'lookout', '', 0),
                      (3, 1, 1, 'major', 'raw error shown', 'final_reviewer', 'tip.cr:9', 0);
             INSERT INTO runs(project_id, role, provider, model, ok, started_at) VALUES
               (1, 'reviewer', 'claude', 'm', 1, 0), (1, 'final_reviewer', 'claude', 'm', 1, 0);
             INSERT INTO settings(project_id, key, value, updated_at) VALUES
               (NULL, 'reviewer.effort', '\"max\"', 0), (1, 'head.model', '\"opus\"', 0),
               (1, 'final_reviewer.model', '\"opus\"', 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let migration = MIGRATOR
            .iter()
            .find(|m| m.version == 27)
            .expect("migration 0027");
        sqlx::raw_sql(migration.sql.as_ref())
            .execute(&pool)
            .await
            .unwrap();
        let findings: Vec<(String, String, String)> =
            sqlx::query_as("SELECT text, source, proof FROM findings ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            findings,
            [
                (
                    "round to cents".into(),
                    "head_review".into(),
                    "tip.cr:1".into()
                ),
                ("a leak".into(), "lookout".into(), String::new()),
                ("raw error shown".into(), "visto".into(), "tip.cr:9".into())
            ]
        );
        let roles: Vec<String> = sqlx::query_scalar("SELECT role FROM runs ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(roles, ["head_review", "visto"]);
        let keys: Vec<String> = sqlx::query_scalar("SELECT key FROM settings ORDER BY key")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(keys, ["head.model"]);
        sqlx::query(
            "INSERT INTO findings(task_id, round, severity, text, source, created_at)
             VALUES (1, 2, 'major', 'print the total', 'head_review', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        for source in ["owner", "reviewer", "final_reviewer"] {
            assert!(
                sqlx::query("UPDATE findings SET source = ? WHERE id = 1")
                    .bind(source)
                    .execute(&pool)
                    .await
                    .is_err(),
                "{source} is no finding source"
            );
        }
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What migration 0030 adds, checked on a database that has the project 1 and the order 1 of `SEED_0030`.
    async fn check_0030_schema(pool: &SqlitePool) {
        // The fallback of a request is one of three values.
        let request = |fallback: &'static str, number: i64| {
            sqlx::query(
                "INSERT INTO requests(project_id, number, title, owner_title, original, created_at, fallback)
                 VALUES (1, ?, 't', 't', 'o', 0, ?)",
            )
            .bind(number)
            .bind(fallback)
            .execute(pool)
        };
        for (number, fallback) in [(10, ""), (11, "trina"), (12, "rumbo")] {
            request(fallback, number).await.unwrap();
        }
        assert!(request("other", 13).await.is_err());
        // Without a fallback the request has none.
        sqlx::query(
            "INSERT INTO requests(project_id, number, title, owner_title, original, created_at)
             VALUES (1, 14, 't', 't', 'o', 0)",
        )
        .execute(pool)
        .await
        .unwrap();
        let none: (String, String, String) = sqlx::query_as(
            "SELECT fallback, fallback_model, fallback_reason FROM requests WHERE number = 14",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(none, (String::new(), String::new(), String::new()));
        // A veto check takes a known subject and verdict and a list for what it broke.
        let check = |subject: &'static str, verdict: &'static str, broken: &'static str| {
            sqlx::query(
                "INSERT INTO veto_checks(project_id, task_id, subject, digest, verdict, broken, created_at)
                 VALUES (1, 1, ?, 'abc', ?, ?, 0)",
            )
            .bind(subject)
            .bind(verdict)
            .bind(broken)
            .execute(pool)
        };
        check("order", "vetoed", r#"["scraping"]"#).await.unwrap();
        check("request", "clear", "[]").await.unwrap();
        check("order", "unjudged", "[]").await.unwrap();
        assert!(check("task", "clear", "[]").await.is_err());
        assert!(check("order", "maybe", "[]").await.is_err());
        assert!(check("order", "clear", "not json").await.is_err());
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM veto_checks")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(rows, 3);
        // The checks go with their order.
        sqlx::query("DELETE FROM tasks WHERE id = 1")
            .execute(pool)
            .await
            .unwrap();
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM veto_checks")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(rows, 0);
        // An option may reroute; an effect that is none of the known ones is still refused.
        sqlx::query("INSERT INTO decisions(id, project_id, title, created_at, updated_at) VALUES (9, 1, 'd', 0, 0)")
            .execute(pool)
            .await
            .unwrap();
        let option = |effect: &'static str| {
            sqlx::query(
                "INSERT INTO decision_options(decision_id, label, effect) VALUES (9, 'o', ?)",
            )
            .bind(effect)
            .execute(pool)
        };
        for effect in ["reroute", "planned", "drop_order", ""] {
            option(effect).await.unwrap();
        }
        assert!(option("elsewhere").await.is_err());
    }

    /// The rows `migration_0030` finds already there.
    const SEED_0030: &str =
        "INSERT INTO projects(id, name, created_at, updated_at) VALUES (1, 'A', 0, 0);
         INSERT INTO tasks(id, project_id, title, created_at, updated_at, state_changed_at)
           VALUES (1, 1, 'order', 0, 0, 0);
         INSERT INTO requests(id, project_id, number, title, owner_title, original, created_at)
           VALUES (1, 1, 1, 't', 't', 'o', 0);";

    /// What runs were charged before it was kept: only a provider paid by use was, whatever name the plan had then.
    #[tokio::test]
    async fn old_runs_on_the_plan_or_local_were_never_charged() {
        let dir = temp_dir("migrate-paid");
        let options = SqliteConnectOptions::new()
            .filename(dir.join("old.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        for m in MIGRATOR.iter().filter(|m| m.version < 33) {
            sqlx::raw_sql(m.sql.as_ref()).execute(&pool).await.unwrap();
        }
        sqlx::raw_sql(SEED_0030).execute(&pool).await.unwrap();
        for provider in ["", "claude", "claude-code", "ollama", "openai"] {
            sqlx::query(
                "INSERT INTO runs(project_id, role, provider, model, ok, started_at, cost_usd)
                 VALUES (1, 'starling', ?, 'm', 1, 0, 2.5)",
            )
            .bind(provider)
            .execute(&pool)
            .await
            .unwrap();
        }
        for m in MIGRATOR.iter().filter(|m| m.version >= 33) {
            sqlx::raw_sql(m.sql.as_ref()).execute(&pool).await.unwrap();
        }
        let charged: Vec<(String, f64)> =
            sqlx::query_as("SELECT provider, paid_usd FROM runs WHERE paid_usd > 0")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(charged, [("openai".to_owned(), 2.5)]);
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Migration 0030 on a database at 0029: what was there keeps its values and gets the new columns empty, and the
    /// options table keeps its rows and its index.
    #[tokio::test]
    async fn migration_0030_applies_on_a_database_at_0029_and_keeps_what_was_there() {
        let dir = temp_dir("migrate-0030");
        let options = SqliteConnectOptions::new()
            .filename(dir.join("old.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        for m in MIGRATOR.iter().filter(|m| m.version < 30) {
            sqlx::raw_sql(m.sql.as_ref()).execute(&pool).await.unwrap();
        }
        sqlx::raw_sql(SEED_0030).execute(&pool).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO order_members(task_id, slot, kind, model, first_model, created_at, updated_at)
               VALUES (1, 1, 'solo', 'm', 'm', 0, 0);
             INSERT INTO runs(project_id, role, provider, model, ok, started_at) VALUES (1, 'builder', 'claude', 'm', 1, 0);
             INSERT INTO decisions(id, project_id, title, created_at, updated_at) VALUES (1, 1, 'd', 0, 0);
             INSERT INTO decision_options(decision_id, label, pros, effect) VALUES
               (1, 'keep', 'fast', 'keep_work'), (1, 'plan', '', 'planned');",
        )
        .execute(&pool)
        .await
        .unwrap();
        let migration = MIGRATOR
            .iter()
            .find(|m| m.version == 30)
            .expect("migration 0030");
        sqlx::raw_sql(migration.sql.as_ref())
            .execute(&pool)
            .await
            .unwrap();
        let member: (String, String) =
            sqlx::query_as("SELECT rerouted_from, reroute_reason FROM order_members")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(member, (String::new(), String::new()));
        let run: String = sqlx::query_scalar("SELECT rerouted_from FROM runs")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(run, "");
        let request: (String, String, String) = sqlx::query_as(
            "SELECT fallback, fallback_model, fallback_reason FROM requests WHERE number = 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(request, (String::new(), String::new(), String::new()));
        let kept: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT label, pros, effect FROM decision_options WHERE decision_id = 1 ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            kept,
            [
                ("keep".into(), "fast".into(), "keep_work".into()),
                ("plan".into(), String::new(), "planned".into())
            ]
        );
        let index: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'decision_options_by_decision'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(index, 1);
        check_0030_schema(&pool).await;
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Migration 0030 on a new database, where every migration runs in order.
    #[tokio::test]
    async fn migration_0030_is_part_of_a_new_database() {
        let (db, dir) = store("fresh-0030").await;
        sqlx::raw_sql(SEED_0030).execute(&db.pool).await.unwrap();
        check_0030_schema(&db.pool).await;
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Migration 0038 on a database at 0037: the specialties that were only a song go, the rest keep their ids, and
    /// none has a kind any more; the songs library keeps the songs they were.
    #[tokio::test]
    async fn migration_0038_leaves_specialties_as_starlings_and_songs_in_the_library() {
        let dir = temp_dir("migrate-0038");
        let options = SqliteConnectOptions::new()
            .filename(dir.join("old.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        for m in MIGRATOR.iter().filter(|m| m.version < 38) {
            sqlx::raw_sql(m.sql.as_ref()).execute(&pool).await.unwrap();
        }
        let kinds: Vec<(String, String)> = sqlx::query_as(
            "SELECT d.key || '.' || s.key, s.kind FROM specialties s JOIN departments d ON d.id = s.department_id
               WHERE s.kind <> 'starling' ORDER BY s.id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert!(kinds.contains(&("engineering.clean_code".into(), "song".into())));
        assert!(kinds.contains(&("engineering.optimisation".into(), "both".into())));
        let starlings: Vec<(i64, String)> =
            sqlx::query_as("SELECT id, key FROM specialties WHERE kind <> 'song' ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        let migration = MIGRATOR
            .iter()
            .find(|m| m.version == 38)
            .expect("migration 0038");
        sqlx::raw_sql(migration.sql.as_ref())
            .execute(&pool)
            .await
            .unwrap();
        let after: Vec<(i64, String)> =
            sqlx::query_as("SELECT id, key FROM specialties ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(after, starlings);
        let kind: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pragma_table_info('specialties') WHERE name = 'kind'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(kind, 0);
        let gone: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM specialties WHERE key IN ('clean_code', 'accessibility')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(gone, 0);
        let optimisation: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM specialties s JOIN departments d ON d.id = s.department_id
               WHERE d.project_id IS NULL AND d.key = 'engineering' AND s.key = 'optimisation'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(optimisation, 1);
        let songs: Vec<String> = sqlx::query_scalar(
            "SELECT d.key || '.' || s.key FROM songs s JOIN departments d ON d.id = s.department_id
               WHERE s.project_id IS NULL
                 AND d.key || '.' || s.key IN ('engineering.clean_code', 'engineering.optimisation', 'uiux.accessibility')
               ORDER BY 1",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            songs,
            [
                "engineering.clean_code",
                "engineering.optimisation",
                "uiux.accessibility"
            ]
        );
        // The unique key of a department's specialties holds after the migration.
        let twice = sqlx::raw_sql(
            "INSERT INTO specialties(department_id, key, name, position)
               SELECT department_id, key, name, 99 FROM specialties WHERE key = 'optimisation'",
        )
        .execute(&pool)
        .await;
        assert!(twice.is_err());
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Migration 0039 on a database at 0038: the options keep their rows and index, and may now place a song.
    #[tokio::test]
    async fn migration_0039_keeps_the_options_and_lets_them_place_a_song() {
        let dir = temp_dir("migrate-0039");
        let options = SqliteConnectOptions::new()
            .filename(dir.join("old.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        for m in MIGRATOR.iter().filter(|m| m.version < 39) {
            sqlx::raw_sql(m.sql.as_ref()).execute(&pool).await.unwrap();
        }
        sqlx::raw_sql(
            "INSERT INTO projects(id, name, created_at, updated_at) VALUES (1, 'A', 0, 0);
             INSERT INTO decisions(id, project_id, title, created_at, updated_at) VALUES (1, 1, 'd', 0, 0);
             INSERT INTO decision_options(decision_id, label, pros, recommended, effect) VALUES
               (1, 'keep', 'fast', 1, 'keep_work'), (1, 'move', '', 0, 'reroute');",
        )
        .execute(&pool)
        .await
        .unwrap();
        let before = sqlx::query(
            "INSERT INTO decision_options(decision_id, label, effect) VALUES (1, 's', 'drop_song')",
        )
        .execute(&pool)
        .await;
        assert!(before.is_err());
        let migration = MIGRATOR
            .iter()
            .find(|m| m.version == 39)
            .expect("migration 0039");
        sqlx::raw_sql(migration.sql.as_ref())
            .execute(&pool)
            .await
            .unwrap();
        let kept: Vec<(String, String, bool, String)> = sqlx::query_as(
            "SELECT label, pros, recommended, effect FROM decision_options WHERE decision_id = 1 ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            kept,
            [
                ("keep".into(), "fast".into(), true, "keep_work".into()),
                ("move".into(), String::new(), false, "reroute".into())
            ]
        );
        let index: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'decision_options_by_decision'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(index, 1);
        // The answer's lookup of its gap goes through the partial index.
        let plan: Vec<(i64, i64, i64, String)> =
            sqlx::query_as("EXPLAIN QUERY PLAN SELECT id FROM song_gaps WHERE decision_id = 1")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert!(
            plan.iter().any(|p| p.3.contains("song_gaps_by_decision")),
            "{plan:?}"
        );
        for effect in crate::work::SONG_EFFECTS.iter().chain(&["reroute", ""]) {
            sqlx::query(
                "INSERT INTO decision_options(decision_id, label, effect) VALUES (1, 'o', ?)",
            )
            .bind(effect)
            .execute(&pool)
            .await
            .unwrap();
        }
        let unknown = sqlx::query(
            "INSERT INTO decision_options(decision_id, label, effect) VALUES (1, 'o', 'elsewhere')",
        )
        .execute(&pool)
        .await;
        assert!(unknown.is_err());
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Migration 0056 on a database at 0055: the options and the owner-only triggers survive the rebuild, and an
    /// option may now keep or drop a temporary specialty.
    #[tokio::test]
    async fn migration_0056_keeps_the_options_and_their_triggers_and_adds_the_specialty_effects() {
        let dir = temp_dir("migrate-0056");
        let options = SqliteConnectOptions::new()
            .filename(dir.join("old.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        for m in MIGRATOR.iter().filter(|m| m.version < 56) {
            sqlx::raw_sql(m.sql.as_ref()).execute(&pool).await.unwrap();
        }
        sqlx::raw_sql(
            "INSERT INTO projects(id, name, created_at, updated_at) VALUES (1, 'A', 0, 0);
             INSERT INTO decisions(id, project_id, title, created_at, updated_at) VALUES (1, 1, 'd', 0, 0);
             INSERT INTO decision_options(id, decision_id, label, pros, recommended, effect) VALUES
               (1, 1, 'keep', 'fast', 1, 'keep_work'), (2, 1, 'yes', '', 0, 'extra_yes');",
        )
        .execute(&pool)
        .await
        .unwrap();
        let before = sqlx::query(
            "INSERT INTO decision_options(decision_id, label, effect) VALUES (1, 'k', 'keep_specialty')",
        )
        .execute(&pool)
        .await;
        assert!(before.is_err());
        let migration = MIGRATOR
            .iter()
            .find(|m| m.version == 56)
            .expect("migration 0056");
        sqlx::raw_sql(migration.sql.as_ref())
            .execute(&pool)
            .await
            .unwrap();
        let kept: Vec<(i64, String, String, bool, String)> = sqlx::query_as(
            "SELECT id, label, pros, recommended, effect FROM decision_options WHERE decision_id = 1 ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            kept,
            [
                (1, "keep".into(), "fast".into(), true, "keep_work".into()),
                (2, "yes".into(), String::new(), false, "extra_yes".into())
            ]
        );
        let index_and_triggers: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_master
             WHERE name IN ('decision_options_by_decision', 'extra_yes_is_the_owners', 'extra_grants_need_the_owner')
             ORDER BY name",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            index_and_triggers,
            [
                "decision_options_by_decision",
                "extra_grants_need_the_owner",
                "extra_yes_is_the_owners"
            ]
        );
        // The rebuilt table still feeds the trigger: only the owner may choose a yes to extra usage.
        let not_owner = sqlx::query(
            "UPDATE decisions SET state = 'decided', decided_by = 'lead', chosen = 2 WHERE id = 1",
        )
        .execute(&pool)
        .await;
        assert!(not_owner.is_err());
        for effect in ["keep_specialty", "drop_specialty", "extra_no", "reroute"] {
            sqlx::query(
                "INSERT INTO decision_options(decision_id, label, effect) VALUES (1, 'o', ?)",
            )
            .bind(effect)
            .execute(&pool)
            .await
            .unwrap();
        }
        let unknown = sqlx::query(
            "INSERT INTO decision_options(decision_id, label, effect) VALUES (1, 'o', 'elsewhere')",
        )
        .execute(&pool)
        .await;
        assert!(unknown.is_err());
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The keys of the house departments that migration 0019 creates, read from its departments list.
    fn departments_of_0019() -> Vec<&'static str> {
        let sql = include_str!("../migrations/0019_departments.sql");
        let start = sql.find("INSERT INTO departments").unwrap();
        let end = sql.find("INSERT INTO specialties").unwrap();
        sql[start..end]
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("('"))
            .filter_map(|row| row.split('\'').next())
            .collect()
    }

    /// Every seeded song on a new database: each house department starts with default songs of real text, each
    /// written once by the seed on the global layer, numbered from 1 within its department.
    #[tokio::test]
    async fn every_house_department_has_seeded_songs_of_real_text() {
        let (db, dir) = store("seed-songs").await;
        let departments: Vec<String> =
            sqlx::query_scalar("SELECT key FROM departments WHERE project_id IS NULL ORDER BY id")
                .fetch_all(&db.pool)
                .await
                .unwrap();
        // The house can gain departments later; the ones 0019 founded must all still be there.
        let founded = departments_of_0019();
        assert_eq!(
            (founded.first(), founded.last()),
            (Some(&"service"), Some(&"analytics")),
            "0019 read whole: {founded:?}"
        );
        for key in &founded {
            assert!(departments.iter().any(|d| d == key), "{key} is missing");
        }

        /// A seeded song with what its versions say (the only one's, when there is just one).
        #[derive(sqlx::FromRow)]
        struct Seeded {
            department: String,
            key: String,
            position: i64,
            versions: i64,
            body: String,
            version: i64,
            author: String,
            global: bool,
        }
        let seeded: Vec<Seeded> = sqlx::query_as(
            "SELECT d.key AS department, s.key, s.position, count(v.id) AS versions,
                    coalesce(max(v.body), '') AS body, coalesce(max(v.version), 0) AS version,
                    coalesce(max(v.author), '') AS author,
                    coalesce(min(v.project_id IS NULL AND v.task_id IS NULL AND v.inherit = 0), 0) AS global
             FROM songs s
             JOIN departments d ON d.id = s.department_id AND d.project_id IS NULL
             LEFT JOIN song_versions v ON v.song_id = s.id
             WHERE s.origin = 'seed' AND s.project_id IS NULL
             GROUP BY s.id ORDER BY d.id, s.position",
        )
        .fetch_all(&db.pool)
        .await
        .unwrap();
        let all_seed: i64 = sqlx::query_scalar("SELECT count(*) FROM songs WHERE origin = 'seed'")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(
            seeded.len() as i64,
            all_seed,
            "a seeded song outside the house"
        );

        for department in &departments {
            let positions: Vec<i64> = seeded
                .iter()
                .filter(|s| &s.department == department)
                .map(|s| s.position)
                .collect();
            assert!(!positions.is_empty(), "{department} has no default song");
            assert!(positions.len() <= 3, "{department}: {positions:?}");
            let expected: Vec<i64> = (1..=positions.len() as i64).collect();
            assert_eq!(positions, expected, "{department}");
        }

        for s in &seeded {
            let song = format!("{}.{}", s.department, s.key);
            assert_eq!(s.versions, 1, "{song}: one version");
            assert_eq!(
                (s.version, s.author.as_str(), s.global),
                (1, "seed", true),
                "{song}"
            );
            // split_whitespace skips the ends, so this counts the words of the trimmed body.
            let words = s.body.split_whitespace().count();
            assert!((80..=250).contains(&words), "{song}: {words} words");
            assert!(
                murmuria_lookout::scan_text(&song, &s.body)
                    .iter()
                    .all(|f| f.rule != murmuria_lookout::Rule::PersonalPath),
                "{song}: a personal path"
            );
            for filler in ["TODO", "TBD", "FIXME", "lorem", "ipsum", "XXX"] {
                assert!(!s.body.contains(filler), "{song}: {filler}");
            }
        }
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn projects_are_created_listed_and_names_are_unique() {
        let (db, dir) = store("projects").await;
        let a = db
            .create_project(NewProject {
                name: " Murmuria ".into(),
                description: String::new(),
                folder: None,
            })
            .await
            .unwrap();
        assert_eq!((a.name.as_str(), a.autorun), ("Murmuria", true));
        assert!(
            db.create_project(NewProject {
                name: "Murmuria".into(),
                description: String::new(),
                folder: None
            })
            .await
            .is_err()
        );
        assert!(
            db.create_project(NewProject {
                name: "  ".into(),
                description: String::new(),
                folder: None
            })
            .await
            .is_err()
        );
        assert_eq!(db.projects().await.unwrap().len(), 1);
        assert_eq!(db.project(a.id).await.unwrap(), Some(a));
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn deleting_a_project_removes_what_hangs_from_it() {
        let (db, dir) = store("cascade").await;
        let p = db
            .create_project(NewProject {
                name: "P".into(),
                description: String::new(),
                folder: None,
            })
            .await
            .unwrap();
        let now = now_ms();
        sqlx::query("INSERT INTO tasks(project_id, title, created_at, updated_at, state_changed_at) VALUES (?, 't', ?, ?, ?)")
            .bind(p.id)
            .bind(now)
            .bind(now)
            .bind(now)
            .execute(&db.pool)
            .await
            .unwrap();
        db.add_cap(NewCap {
            project_id: Some(p.id),
            window: Window::Weekly,
            pct: 50.0,
            may_exceed_global: false,
            starts_at: None,
            ends_at: None,
            ends_on_event: None,
            reason: String::new(),
        })
        .await
        .unwrap();
        sqlx::query("DELETE FROM projects WHERE id = ?")
            .bind(p.id)
            .execute(&db.pool)
            .await
            .unwrap();
        let left: i64 = sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM tasks) + (SELECT count(*) FROM usage_caps)",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(left, 0);
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn strict_tables_refuse_wrong_types_and_bad_values() {
        let (db, dir) = store("strict").await;
        let wrong_type = sqlx::query(
            "INSERT INTO projects(name, created_at, updated_at) VALUES ('x', 'yesterday', 0)",
        )
        .execute(&db.pool)
        .await;
        assert!(wrong_type.is_err());
        let over_100 =
            sqlx::query("INSERT INTO usage_caps(pct, starts_at, created_at) VALUES (150, 0, 0)")
                .execute(&db.pool)
                .await;
        assert!(over_100.is_err());
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// SQLite before 3.54.0 can leak memory through a crafted WAL file (RUSTSEC-2026-0459, CVE-2026-119375).
    #[tokio::test]
    async fn the_bundled_sqlite_has_the_wal_fix() {
        let (db, dir) = store("version").await;
        let version: String = sqlx::query_scalar("SELECT sqlite_version()")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        let parts: Vec<u32> = version.split('.').filter_map(|p| p.parse().ok()).collect();
        assert!(
            parts.as_slice() >= [3, 54, 0].as_slice(),
            "SQLite {version} is older than 3.54.0"
        );
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_database_with_history_is_copied_before_a_migration_changes_it() {
        let dir = temp_dir("backup");
        let pool = open(&dir.join("murmuria.db")).await.expect("open");
        let backups = dir.join("backups");
        // Up to date: nothing to copy, and a new database was never copied either.
        assert_eq!(
            backup_before_migrations(&pool, &backups).await.unwrap(),
            None
        );
        assert!(!backups.exists());

        // The last migration looks pending again.
        let last = MIGRATOR.iter().map(|m| m.version).max().unwrap();
        sqlx::query("DELETE FROM _sqlx_migrations WHERE version = ?")
            .bind(last)
            .execute(&pool)
            .await
            .unwrap();
        let copy = backup_before_migrations(&pool, &backups)
            .await
            .unwrap()
            .expect("a copy");
        let name = copy.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.ends_with(&format!("-before-{last:04}.db")), "{name}");
        let copied = SqlitePool::connect_with(SqliteConnectOptions::new().filename(&copy))
            .await
            .unwrap();
        let tables: i64 =
            sqlx::query_scalar("SELECT count(*) FROM sqlite_master WHERE name = 'projects'")
                .fetch_one(&copied)
                .await
                .unwrap();
        assert_eq!(tables, 1);
    }

    #[test]
    fn only_the_newest_copies_are_kept() {
        let dir = temp_dir("prune");
        for day in 1..=7 {
            std::fs::write(
                dir.join(format!("murmuria-202612{day:02}-000000-before-0013.db")),
                "x",
            )
            .unwrap();
        }
        std::fs::write(dir.join("notes.txt"), "keep me").unwrap();
        std::fs::write(dir.join("murmuria-20261201-000000-daily.db"), "x").unwrap();
        prune_backups(&dir, "-before-", 5);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        left.sort();
        // Five copies before a migration, the daily one (another kind) and the unrelated file.
        assert_eq!(left.len(), 7);
        assert_eq!(left[0], "murmuria-20261201-000000-daily.db");
        assert_eq!(left[1], "murmuria-20261203-000000-before-0013.db");
        assert!(left.contains(&"notes.txt".to_string()));
    }

    #[tokio::test]
    async fn a_daily_copy_is_made_once_a_day() {
        let dir = temp_dir("daily");
        let pool = open(&dir.join("murmuria.db")).await.expect("open");
        let backups = dir.join("backups");
        let first = backup_daily(&pool, &backups).await.unwrap();
        assert!(first.is_some_and(|f| f.exists()));
        // Made just now: no second copy today.
        assert_eq!(backup_daily(&pool, &backups).await.unwrap(), None);
        assert_eq!(copies(&backups, "-daily.db").len(), 1);
    }

    #[tokio::test]
    async fn migration_0035_keeps_old_usage_events_and_gives_them_the_manual_source() {
        let dir = temp_dir("migrate-0035");
        let options = SqliteConnectOptions::new()
            .filename(dir.join("old.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        sqlx::raw_sql(include_str!("../migrations/0001_schema.sql"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO usage_events(name, at) VALUES ('reset_used', 20), ('plan_change', 10);",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::raw_sql(include_str!("../migrations/0035_usage_event_details.sql"))
            .execute(&pool)
            .await
            .unwrap();
        let store = Sqlite { pool: pool.clone() };
        let kept = store.usage_events().await.unwrap();
        let kept: Vec<_> = kept
            .iter()
            .map(|e| {
                (
                    e.name.as_str(),
                    e.at,
                    e.provider.as_str(),
                    e.window.as_str(),
                    e.source.as_str(),
                )
            })
            .collect();
        assert_eq!(
            kept,
            [
                ("plan_change", 10, "", "", "manual"),
                ("reset_used", 20, "", "", "manual")
            ]
        );
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn an_event_is_kept_with_its_source_and_once() {
        let (db, dir) = store("usage-events").await;
        let detected = NewEvent {
            provider: "claude".into(),
            window: "five_hour".into(),
            source: "detected".into(),
            evidence: "reset used".into(),
            ..NewEvent::manual("reset_used", 100)
        };
        let id = db.record_usage_event(detected.clone()).await.unwrap();
        assert!(id.is_some());
        assert_eq!(db.record_usage_event(detected).await.unwrap(), None);
        // The same name and time about the account as a whole is another event.
        let manual = db
            .record_usage_event(NewEvent::manual("reset_used", 100))
            .await
            .unwrap();
        assert!(manual.is_some_and(|m| Some(m) != id));
        let all = db.usage_events().await.unwrap();
        assert_eq!(all.len(), 2);
        let seen = all.iter().find(|e| e.source == "detected").unwrap();
        assert_eq!(
            (
                seen.provider.as_str(),
                seen.window.as_str(),
                seen.evidence.as_str()
            ),
            ("claude", "five_hour", "reset used")
        );
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
