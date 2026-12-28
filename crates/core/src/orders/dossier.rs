//! The dossier of a piece or a request: every agent call that worked for it, one row each, oldest first, with what
//! the call was given and what it came to.

use std::collections::HashMap;

use serde::Serialize;

use crate::db::Sqlite;

use super::warning::{KIND, Warning};

/// One agent call of a dossier.
#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow)]
pub struct DossierRow {
    pub run_id: i64,
    pub started_at: i64,
    /// The task the run belongs to (a piece or one of its orders); None for a request's own calls.
    pub task_id: Option<i64>,
    pub task_title: String,
    /// `W-<piece>.<position>` for a work order's calls, else empty.
    pub order_code: String,
    pub role: String,
    /// The seat of the order's formation the run worked in.
    pub member: Option<i64>,
    /// The department key that owns the task, and the name of its head.
    pub department: String,
    pub head: String,
    /// The order's specialty key, and its name when a head made it to measure (else empty: the key names it).
    pub specialty: String,
    pub specialty_name: String,
    pub provider: String,
    pub model: String,
    pub effort: String,
    /// The order's songs, by name.
    #[sqlx(skip)]
    pub songs: Vec<String>,
    #[serde(skip)]
    song_refs: String,
    /// The size of the whole message the call received, in characters.
    pub brief_chars: i64,
    /// The part of it the head chose to pass, in characters.
    pub passed_chars: i64,
    /// What it read: the new tokens and the ones from the cache.
    pub tokens_read: i64,
    pub tokens_out: i64,
    pub cost_usd: f64,
    pub paid_usd: f64,
    pub duration_ms: i64,
    pub ok: bool,
    pub outcome: String,
    pub escalated_from: String,
    pub rerouted_from: String,
    /// The event of the order that holds Cifra's warning, as it was kept; empty when the order has none.
    #[serde(skip)]
    warning_note: String,
    /// Cifra's warning for this call: it passed the head's part over the threshold the order's warning saw.
    #[sqlx(skip)]
    pub context_warning: Option<Warning>,
}

impl DossierRow {
    /// The warning of the order's event for this call, with this call's own size: only a starling's call, and only
    /// when its passed part is over the threshold the event saw (another round may have passed less).
    fn warning(&self) -> Option<Warning> {
        let seen = Warning::from_note(&self.warning_note)?;
        (self.role == "starling" && self.passed_chars > seen.threshold).then_some(Warning {
            chars: self.passed_chars,
            ..seen
        })
    }
}

/// The runs of the dossier's scope: a task (`?2`: the task and its orders) or a request (`?3`: its own calls, its
/// pieces and their orders). A literal, for `concat!`.
macro_rules! scope {
    () => {
        "r.project_id = ?1 AND (
    (?2 IS NOT NULL AND (r.task_id = ?2 OR r.task_id IN (SELECT task_id FROM work_orders WHERE piece_id = ?2)))
 OR (?3 IS NOT NULL AND (r.request_id = ?3
       OR r.task_id IN (SELECT id FROM tasks WHERE request_id = ?3)
       OR r.task_id IN (SELECT w2.task_id FROM work_orders w2 JOIN tasks p2 ON p2.id = w2.piece_id
                        WHERE p2.request_id = ?3))))"
    };
}

impl Sqlite {
    /// The runs of a task (`task`) or of a request (`request`, its id), oldest first: one query for the runs and one
    /// for the names of the project's songs.
    pub(super) async fn dossier_rows(
        &self,
        project: i64,
        task: Option<i64>,
        request: Option<i64>,
    ) -> Result<Vec<DossierRow>, sqlx::Error> {
        let mut rows: Vec<DossierRow> = sqlx::query_as(concat!(
            "SELECT r.id AS run_id, r.started_at, r.task_id,
                    coalesce(nullif(t.owner_title, ''), t.title, '') AS task_title,
                    CASE WHEN w.task_id IS NULL THEN '' ELSE 'W-' || w.piece_id || '.' || w.position END AS order_code,
                    r.role, r.member, ",
            super::run_department!("?5"),
            " AS department,
                    coalesce((SELECT d.head FROM departments d
                              WHERE d.key = ",
            super::run_department!("?5"),
            "
                                AND (d.project_id = r.project_id OR d.project_id IS NULL)
                              ORDER BY d.project_id IS NULL LIMIT 1), '') AS head,
                    coalesce(w.specialty, '') AS specialty,
                    coalesce((SELECT c.name FROM custom_specialties c
                              WHERE c.project_id = r.project_id AND c.key = w.specialty
                              ORDER BY c.id LIMIT 1), '') AS specialty_name,
                    r.provider, r.model, r.effort,
                    coalesce(w.songs, '') AS song_refs,
                    r.brief_chars, r.passed_chars,
                    r.tokens_in + r.tokens_cache AS tokens_read, r.tokens_out,
                    r.cost_usd, r.paid_usd, r.duration_ms, r.ok, r.outcome, r.escalated_from, r.rerouted_from,
                    coalesce((SELECT e.note FROM task_events e WHERE e.task_id = r.task_id AND e.kind = ?4
                              ORDER BY e.id LIMIT 1), '') AS warning_note
             FROM runs r
             LEFT JOIN tasks t ON t.id = r.task_id
             LEFT JOIN work_orders w ON w.task_id = r.task_id
             LEFT JOIN tasks p ON p.id = w.piece_id
             WHERE ",
            scope!(),
            "
             ORDER BY r.started_at, r.id"
        ))
        .bind(project)
        .bind(task)
        .bind(request)
        .bind(KIND)
        .bind(super::DEFAULT_DEPARTMENT)
        .fetch_all(&self.pool)
        .await?;
        for r in &mut rows {
            r.context_warning = r.warning();
        }
        if rows.iter().any(|r| !r.song_refs.trim().is_empty()) {
            // The project's own songs come after the house's, so they win a shared key.
            let names: HashMap<String, String> = sqlx::query_as(
                "SELECT d.key || '.' || s.key, s.name
                 FROM songs s JOIN departments d ON d.id = s.department_id
                 WHERE (s.project_id IS NULL OR s.project_id = ?1) AND (d.project_id IS NULL OR d.project_id = ?1)
                 ORDER BY s.project_id IS NOT NULL, s.id",
            )
            .bind(project)
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .collect();
            for r in &mut rows {
                r.songs = r
                    .song_refs
                    .split_whitespace()
                    .map(|s| names.get(s).cloned().unwrap_or_else(|| s.to_owned()))
                    .collect();
            }
        }
        Ok(rows)
    }
}
