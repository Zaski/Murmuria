//! The database (migrations/0001_schema.sql). Only the core opens it (record 0001). Access goes through store
//! traits, so the engine behind them can change without touching the API (record 0004, W2).

use std::future::Future;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};

use crate::caps::{CapRule, UsageEvent};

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
    MIGRATOR.run(&pool).await?;
    Ok(pool)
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
    fn add_cap(&self, cap: NewCap) -> impl Future<Output = Result<i64, sqlx::Error>> + Send;
    fn record_usage_event(
        &self,
        name: &str,
        at: i64,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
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
        sqlx::query_as("SELECT name, at FROM usage_events")
            .fetch_all(&self.pool)
            .await
    }

    async fn spend_since(&self, since: i64) -> Result<Vec<Spend>, sqlx::Error> {
        sqlx::query_as(
            "SELECT project_id, started_at, cost_usd FROM runs WHERE started_at > ? AND cost_usd > 0",
        )
        .bind(since)
        .fetch_all(&self.pool)
        .await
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

    async fn record_usage_event(&self, name: &str, at: i64) -> Result<(), sqlx::Error> {
        sqlx::query("INSERT OR IGNORE INTO usage_events(name, at) VALUES (?, ?)")
            .bind(name)
            .bind(at)
            .execute(&self.pool)
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("mu-core-{tag}-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    pub async fn store(tag: &str) -> (Sqlite, std::path::PathBuf) {
        let dir = temp_dir(tag);
        (
            Sqlite {
                pool: open(&dir.join("murmuria.db")).await.expect("open"),
            },
            dir,
        )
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
}
