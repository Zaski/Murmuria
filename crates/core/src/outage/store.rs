//! The database side of paid extra usage (`extra_grants`): a grant is opened together with its first question, moves
//! between its states only from the state it was read in, and spends what its runs paid. The schema refuses on its
//! own a grant armed without the owner's two yeses (migration 0040).

use std::future::Future;

use serde::Serialize;

use crate::db::Sqlite;
use crate::work::{NewDecision, insert_decision};

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct ExtraGrant {
    pub id: i64,
    pub project_id: i64,
    /// asked, first_yes, armed, revoked or ended.
    pub state: String,
    /// The most it may spend, in US dollars, as the owner was asked for it.
    pub cap_usd: f64,
    pub first_decision_id: Option<i64>,
    /// The confirmation, once the first yes opened it.
    pub second_decision_id: Option<i64>,
    pub asked_at: i64,
    pub first_yes_at: Option<i64>,
    pub armed_at: Option<i64>,
    pub closed_at: Option<i64>,
}

/// Where a grant goes from the state it was read in.
#[derive(Debug, Clone, PartialEq)]
pub enum Shift {
    /// The owner's first yes: the confirmation opens, a new round of `second.iterates` when there was one.
    FirstYes { second: Box<NewDecision> },
    /// The owner confirmed.
    Arm,
    /// The owner said no.
    Revoke,
}

pub trait ExtraStore: Clone + Send + Sync + 'static {
    /// Opens a grant of up to `cap_usd` with its first question, in one transaction. None when the project has a
    /// grant that has not ended: one at a time.
    fn open_extra_grant(
        &self,
        project: i64,
        cap_usd: f64,
        first: NewDecision,
        now: i64,
    ) -> impl Future<Output = Result<Option<ExtraGrant>, sqlx::Error>> + Send;
    /// The project's grant that has not ended, if any.
    fn extra_grant(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Option<ExtraGrant>, sqlx::Error>> + Send;
    /// The grant one of whose two questions is `decision`: the first, or a round of the confirmation, this one or
    /// one before it.
    fn extra_grant_of(
        &self,
        decision: i64,
    ) -> impl Future<Output = Result<Option<ExtraGrant>, sqlx::Error>> + Send;
    /// Moves a grant that is still in `from`, in one transaction with the question it opens. None when it is no
    /// longer in `from` (another answer moved it first).
    fn shift_extra_grant(
        &self,
        grant: i64,
        from: &str,
        to: Shift,
        now: i64,
    ) -> impl Future<Output = Result<Option<ExtraGrant>, sqlx::Error>> + Send;
    /// The plan's window started again: every grant that has not ended ends. The projects they were of come back.
    fn end_extra_grants(
        &self,
        now: i64,
    ) -> impl Future<Output = Result<Vec<i64>, sqlx::Error>> + Send;
    /// What the grant's runs were charged, in US dollars.
    fn extra_spent(&self, grant: i64) -> impl Future<Output = Result<f64, sqlx::Error>> + Send;
    /// A way past `provider`'s limit opened for the project (its grant was armed, its starlings may go another way):
    /// its tasks waiting on that limit go back to work now, each with a `resumed` event noted `note`. Their ids.
    fn release_limit_paused(
        &self,
        project: i64,
        provider: &str,
        note: &str,
        now: i64,
    ) -> impl Future<Output = Result<Vec<i64>, sqlx::Error>> + Send;
    /// The most one of the project's `last` runs of `role` would have cost paid by use; None when it has none.
    fn costliest_recent_run(
        &self,
        project: i64,
        role: &str,
        last: i64,
    ) -> impl Future<Output = Result<Option<f64>, sqlx::Error>> + Send;
}

/// A grant's columns, in the order of [`ExtraGrant`].
macro_rules! columns {
    () => {
        "id, project_id, state, cap_usd, first_decision_id, second_decision_id, asked_at, first_yes_at, armed_at, \
         closed_at"
    };
}

impl ExtraStore for Sqlite {
    async fn open_extra_grant(
        &self,
        project: i64,
        cap_usd: f64,
        first: NewDecision,
        now: i64,
    ) -> Result<Option<ExtraGrant>, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let current: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM extra_grants WHERE project_id = ? AND state <> 'ended'",
        )
        .bind(project)
        .fetch_optional(&mut *tx)
        .await?;
        if current.is_some() {
            return Ok(None);
        }
        let decision = insert_decision(&mut tx, project, &first, now).await?;
        let grant = sqlx::query_as(concat!(
            "INSERT INTO extra_grants(project_id, cap_usd, first_decision_id, asked_at) VALUES (?, ?, ?, ?) RETURNING ",
            columns!()
        ))
        .bind(project)
        .bind(cap_usd)
        .bind(decision)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(grant))
    }

    async fn extra_grant(&self, project: i64) -> Result<Option<ExtraGrant>, sqlx::Error> {
        sqlx::query_as(concat!(
            "SELECT ",
            columns!(),
            " FROM extra_grants WHERE project_id = ? AND state <> 'ended'"
        ))
        .bind(project)
        .fetch_optional(&self.pool)
        .await
    }

    async fn extra_grant_of(&self, decision: i64) -> Result<Option<ExtraGrant>, sqlx::Error> {
        sqlx::query_as(concat!(
            "WITH RECURSIVE later(id) AS (
               SELECT ?1 UNION SELECT d.id FROM decisions d JOIN later l ON d.previous_id = l.id
             )
             SELECT ",
            columns!(),
            " FROM extra_grants WHERE first_decision_id = ?1 OR second_decision_id IN (SELECT id FROM later)
             ORDER BY id DESC LIMIT 1"
        ))
        .bind(decision)
        .fetch_optional(&self.pool)
        .await
    }

    async fn shift_extra_grant(
        &self,
        grant: i64,
        from: &str,
        to: Shift,
        now: i64,
    ) -> Result<Option<ExtraGrant>, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let project: Option<i64> =
            sqlx::query_scalar("SELECT project_id FROM extra_grants WHERE id = ? AND state = ?")
                .bind(grant)
                .bind(from)
                .fetch_optional(&mut *tx)
                .await?;
        let Some(project) = project else {
            return Ok(None);
        };
        let moved = match to {
            Shift::FirstYes { second } => {
                let second = insert_decision(&mut tx, project, &second, now).await?;
                sqlx::query(
                    "UPDATE extra_grants SET state = 'first_yes', second_decision_id = ?, first_yes_at = ?,
                       armed_at = NULL, closed_at = NULL
                     WHERE id = ? AND state = ?",
                )
                .bind(second)
                .bind(now)
                .bind(grant)
                .bind(from)
                .execute(&mut *tx)
                .await?
            }
            Shift::Arm => {
                sqlx::query("UPDATE extra_grants SET state = 'armed', armed_at = ? WHERE id = ? AND state = ?")
                    .bind(now)
                    .bind(grant)
                    .bind(from)
                    .execute(&mut *tx)
                    .await?
            }
            Shift::Revoke => {
                sqlx::query(
                    "UPDATE extra_grants SET state = 'revoked', closed_at = ? WHERE id = ? AND state = ?",
                )
                .bind(now)
                .bind(grant)
                .bind(from)
                .execute(&mut *tx)
                .await?
            }
        };
        if moved.rows_affected() == 0 {
            return Ok(None);
        }
        let grant = sqlx::query_as(concat!(
            "SELECT ",
            columns!(),
            " FROM extra_grants WHERE id = ?"
        ))
        .bind(grant)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(grant))
    }

    async fn end_extra_grants(&self, now: i64) -> Result<Vec<i64>, sqlx::Error> {
        sqlx::query_scalar(
            "UPDATE extra_grants SET state = 'ended', closed_at = ? WHERE state <> 'ended' RETURNING project_id",
        )
        .bind(now)
        .fetch_all(&self.pool)
        .await
    }

    async fn extra_spent(&self, grant: i64) -> Result<f64, sqlx::Error> {
        sqlx::query_scalar("SELECT coalesce(sum(paid_usd), 0.0) FROM runs WHERE extra_grant_id = ?")
            .bind(grant)
            .fetch_one(&self.pool)
            .await
    }

    async fn release_limit_paused(
        &self,
        project: i64,
        provider: &str,
        note: &str,
        now: i64,
    ) -> Result<Vec<i64>, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let paused: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, pause_reason FROM tasks
             WHERE project_id = ? AND state = 'todo' AND pause_reason LIKE 'limit|%' ORDER BY id",
        )
        .bind(project)
        .fetch_all(&mut *tx)
        .await?;
        let mut released = Vec::new();
        for (task, reason) in paused {
            if !crate::usage::limit_of(&reason, provider) {
                continue;
            }
            sqlx::query("UPDATE tasks SET paused_until = ?2, pause_reason = '', updated_at = ?2 WHERE id = ?1")
                .bind(task)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "INSERT INTO task_events(task_id, kind, note, created_at) VALUES (?, 'resumed', ?, ?)",
            )
            .bind(task)
            .bind(note)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            released.push(task);
        }
        tx.commit().await?;
        Ok(released)
    }

    async fn costliest_recent_run(
        &self,
        project: i64,
        role: &str,
        last: i64,
    ) -> Result<Option<f64>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT max(cost_usd) FROM (
               SELECT cost_usd FROM runs WHERE project_id = ? AND role = ? ORDER BY started_at DESC, id DESC LIMIT ?
             )",
        )
        .bind(project)
        .bind(role)
        .bind(last)
        .fetch_one(&self.pool)
        .await
    }
}
