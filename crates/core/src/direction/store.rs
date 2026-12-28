//! Project direction in the database: its durable jobs, the versioned plans with their team, tasks, council and
//! consults, the decisions it records for the owner, and the reads the panel and Trina use (one query each).

use std::collections::HashMap;
use std::future::Future;

use serde::Serialize;

use crate::db::{Sqlite, now_ms};
use crate::departments::{DepartmentStore, DepartmentView};
use crate::requests::{RequestStore, RequestView, Term};
use crate::work::{Filing, NewDecision, NewOption, NewTask, insert_decision, insert_tasks};

use super::plan::{Estimate, Plan};

/// A request's job for Project direction: plan it, or plan it again.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Job {
    pub id: i64,
    pub request_id: i64,
    pub number: i64,
    pub kind: String,
    pub note: String,
    pub decision_id: Option<i64>,
    pub attempts: i64,
}

/// What the request list shows of a request's latest plan.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DirectionBrief {
    pub version: i64,
    /// The plan's state: kickoff, filed, done, dropped or fallback (a request a veto stopped has no plan: its state
    /// is `vetoed`).
    pub state: String,
    pub size: String,
    pub types: Vec<String>,
    pub coordination: String,
    pub template: String,
    /// The convened departments (also those already dismissed), in relay order.
    pub departments: Vec<String>,
    pub week_pct: Option<f64>,
    pub fits: bool,
    /// The kickoff decision while the plan waits for the owner's go-ahead.
    pub kickoff_decision: Option<i64>,
    pub task_count: i64,
    pub tasks_done: i64,
    pub owner_summary: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PlanEstimate {
    pub usd: f64,
    pub spent_usd: f64,
    pub basis: String,
    pub week_budget_usd: f64,
    pub week_pct: Option<f64>,
    pub used_pct: Option<f64>,
    pub left_pct: Option<f64>,
    pub fits: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PlanMember {
    pub department: String,
    pub position: i64,
    /// convened, dismissed, left_out or unavailable.
    pub state: String,
    pub from_template: bool,
    pub why: String,
    pub owner_why: String,
    pub points: Vec<String>,
    pub assignment: String,
    pub context: String,
    pub dismissed_at: Option<i64>,
    /// The department's name (English) and head, and the head's portrait, for the panel.
    pub name: String,
    pub head: String,
    pub portrait: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PlannedTaskView {
    pub position: i64,
    pub department: String,
    pub title: String,
    pub objective: String,
    pub done_when: String,
    pub size: String,
    pub after: Vec<i64>,
    pub task_id: Option<i64>,
    /// The filed task's state and stage; None before it is filed.
    pub task_state: Option<String>,
    pub task_stage: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow)]
pub struct CouncilEntry {
    pub round: i64,
    pub department: String,
    pub agreed: bool,
    pub objection: String,
    pub evidence: String,
    pub change: String,
    pub ruling: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow)]
pub struct Consult {
    pub department: String,
    pub specialty: String,
    pub question: String,
    pub answer: String,
    pub evidence: String,
}

/// A choice Project direction made or proposes for the owner, as the plan page lists it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow)]
pub struct BehalfView {
    pub id: i64,
    pub title: String,
    pub summary: String,
    pub state: String,
    pub decided_by: Option<String>,
    pub basis: String,
    pub chosen_label: String,
    pub recommended_label: String,
    /// The owner chose another option than Rumbo's: the choice was revoked.
    pub revoked: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PlanView {
    pub id: i64,
    pub request_id: i64,
    pub number: i64,
    pub version: i64,
    pub state: String,
    pub size: String,
    pub types: Vec<String>,
    pub criticality: String,
    pub template: String,
    pub coordination: String,
    pub council_rounds: i64,
    pub consulted: bool,
    pub needs_owner: bool,
    pub summary: String,
    pub owner_summary: String,
    pub estimate: PlanEstimate,
    pub kickoff: bool,
    pub decision_id: Option<i64>,
    pub uncovered: Vec<String>,
    pub unsettled: Vec<String>,
    pub owner_note: String,
    pub team: Vec<PlanMember>,
    pub tasks: Vec<PlannedTaskView>,
    pub council: Vec<CouncilEntry>,
    pub consults: Vec<Consult>,
    pub decisions: Vec<BehalfView>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A choice the owner fixed for a request.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fixed {
    pub title: String,
    pub chosen: String,
    pub notes: String,
}

impl Fixed {
    /// As Rumbo reads it.
    pub fn line(&self) -> String {
        let mut s = format!("{}: {}", self.title, self.chosen);
        if !self.notes.trim().is_empty() {
            s.push_str(&format!(" (the owner's notes: {})", self.notes.trim()));
        }
        s
    }
}

/// Everything a direction job reads about its request.
#[derive(Debug, Clone)]
pub struct DirectionInput {
    pub request: RequestView,
    pub terms: Vec<Term>,
    pub departments: Vec<DepartmentView>,
    pub exposed: bool,
    pub fixed: Vec<Fixed>,
    /// The latest plan, if any.
    pub current: Option<PlanView>,
    /// The plans of the requests this one refers to, one line each.
    pub earlier: Vec<String>,
}

/// A plan ready to store.
#[derive(Debug, Clone)]
pub struct NewPlan<'a> {
    pub project: i64,
    pub request: &'a RequestView,
    pub plan: &'a Plan,
    /// kickoff, filed or fallback.
    pub state: &'a str,
    pub council_rounds: i64,
    pub consulted: bool,
    pub council: &'a [CouncilEntry],
    pub consults: &'a [Consult],
    pub estimate: &'a Estimate,
    pub autopilot: bool,
    pub owner_note: &'a str,
    /// The plan's tasks as the pipeline files them, in order.
    pub tasks: &'a [NewTask],
    /// The request's waiting jobs up to this one are done with the plan, in the same transaction.
    pub last_job: Option<i64>,
}

/// What storing a plan did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Saved {
    pub plan_id: i64,
    pub version: i64,
    /// The kickoff decision, when the plan waits for the go-ahead.
    pub decision_id: Option<i64>,
    pub filed: Vec<i64>,
    /// Tasks of the earlier plan that had not started and were cancelled.
    pub cancelled: Vec<i64>,
    /// Work orders of the cancelled pieces that were working, so their agents can be stopped.
    pub stopped: Vec<i64>,
    /// Departments the earlier plan convened and this one does not.
    pub released: Vec<String>,
    pub behalf: Vec<i64>,
}

/// What a finished task changed in its request's plan.
#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct AfterTask {
    pub project: i64,
    pub request_id: i64,
    pub number: i64,
    pub owner_title: String,
    pub plan_id: i64,
    pub version: i64,
    /// Departments whose work for the request is over.
    #[sqlx(skip)]
    pub released: Vec<String>,
    #[sqlx(skip)]
    pub all_done: bool,
    pub estimate_usd: f64,
    pub over_warned: bool,
    /// The sizes of the plan's tasks not finished yet.
    #[sqlx(skip)]
    pub remaining: Vec<String>,
}

pub trait DirectionStore: Clone + Send + Sync + 'static {
    /// Queue a job for a request.
    fn enqueue(
        &self,
        request_id: i64,
        kind: &str,
        note: &str,
        decision: Option<i64>,
    ) -> impl Future<Output = Result<i64, sqlx::Error>> + Send;
    /// The projects with a job waiting.
    fn pending_projects(&self) -> impl Future<Output = Result<Vec<i64>, sqlx::Error>> + Send;
    /// The project's oldest waiting job.
    fn next_job(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Option<Job>, sqlx::Error>> + Send;
    /// Every waiting job of a request as (id, note), oldest first: one plan answers them all.
    fn pending_jobs(
        &self,
        request_id: i64,
    ) -> impl Future<Output = Result<Vec<(i64, String)>, sqlx::Error>> + Send;
    /// The project and number of a request.
    fn request_number(
        &self,
        request_id: i64,
    ) -> impl Future<Output = Result<Option<(i64, i64)>, sqlx::Error>> + Send;
    /// One more failed attempt at a job; returns how many it has now.
    fn count_attempt(&self, job: i64) -> impl Future<Output = Result<i64, sqlx::Error>> + Send;
    /// Every waiting job of a request up to `last` is done.
    fn finish_jobs(
        &self,
        request_id: i64,
        last: i64,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// A request's English brief breaks a veto of work, or cannot be judged: its waiting jobs up to `last` are
    /// closed with no new plan and, when it has no plan yet, it is marked `vetoed`, in one transaction. A request
    /// with a plan keeps its plan's state: its tasks are not stopped.
    fn veto_request(
        &self,
        request_id: i64,
        last: i64,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// The owner's vetoes changed: what one of them stopped is planned again, in this project or, with none, in every
    /// one. Gives the projects with something to plan.
    fn plan_vetoed_again(
        &self,
        project: Option<i64>,
    ) -> impl Future<Output = Result<Vec<i64>, sqlx::Error>> + Send;
    /// Who coordinates the request in Rumbo's place (`rumbo`, or `trina`): the model that does and why, stored in one
    /// transaction. False when the request has a fallback already, which stays as it is.
    fn set_fallback(
        &self,
        request_id: i64,
        kind: &str,
        model: &str,
        reason: &str,
    ) -> impl Future<Output = Result<bool, sqlx::Error>> + Send;
    fn direction_input(
        &self,
        project: i64,
        number: i64,
    ) -> impl Future<Output = Result<Option<DirectionInput>, sqlx::Error>> + Send;
    /// Finished tasks of the last 90 days as (of this project, size, cost): one grouped query.
    fn size_costs(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<(bool, String, f64)>, sqlx::Error>> + Send;
    /// What a request spent: its own runs and its tasks' runs.
    fn request_spend(
        &self,
        request_id: i64,
    ) -> impl Future<Output = Result<f64, sqlx::Error>> + Send;
    fn save_plan(
        &self,
        new: NewPlan<'_>,
    ) -> impl Future<Output = Result<Saved, sqlx::Error>> + Send;
    /// The owner goes ahead with a plan waiting at its kickoff: its tasks are filed. None when it was not waiting.
    fn go_ahead(
        &self,
        plan: i64,
    ) -> impl Future<Output = Result<Option<Vec<i64>>, sqlx::Error>> + Send;
    /// The owner does not go on with a plan waiting at its kickoff.
    fn drop_plan(&self, plan: i64) -> impl Future<Output = Result<bool, sqlx::Error>> + Send;
    /// The latest plan of R-`number`.
    fn plan_view(
        &self,
        project: i64,
        number: i64,
    ) -> impl Future<Output = Result<Option<PlanView>, sqlx::Error>> + Send;
    /// The plan a kickoff decision belongs to.
    fn plan_of_decision(
        &self,
        decision: i64,
    ) -> impl Future<Output = Result<Option<i64>, sqlx::Error>> + Send;
    /// The latest plan of every request of the project, by request id.
    fn briefs(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<HashMap<i64, DirectionBrief>, sqlx::Error>> + Send;
    /// One line per recent request on what Project direction made of it, the oldest first, for Trina.
    fn plan_lines(
        &self,
        project: i64,
        limit: i64,
    ) -> impl Future<Output = Result<Vec<String>, sqlx::Error>> + Send;
    /// Release what a finished task finishes in its plan. None when the task is not a plan's.
    fn after_task(
        &self,
        task: i64,
    ) -> impl Future<Output = Result<Option<AfterTask>, sqlx::Error>> + Send;
    /// Mark the plan's over-budget warning as given; false when it already was.
    fn warn_over(&self, plan: i64) -> impl Future<Output = Result<bool, sqlx::Error>> + Send;
}

/// Queue a job inside a transaction (with the request, so a request is never stored without it).
pub(crate) async fn enqueue_in(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    request_id: i64,
    kind: &str,
    note: &str,
    decision: Option<i64>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO direction_jobs(request_id, kind, note, decision_id, created_at) VALUES (?, ?, ?, ?, ?)
         RETURNING id",
    )
    .bind(request_id)
    .bind(kind)
    .bind(note)
    .bind(decision)
    .bind(now_ms())
    .fetch_one(&mut **tx)
    .await
}

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_owned).collect()
}

#[derive(sqlx::FromRow)]
struct PlanRow {
    id: i64,
    request_id: i64,
    version: i64,
    state: String,
    size: String,
    types: String,
    criticality: String,
    template: String,
    coordination: String,
    council_rounds: i64,
    consulted: bool,
    needs_owner: bool,
    summary: String,
    owner_summary: String,
    estimate_usd: f64,
    spent_usd: f64,
    estimate_basis: String,
    week_budget_usd: f64,
    week_pct: Option<f64>,
    week_used_pct: Option<f64>,
    week_left_pct: Option<f64>,
    fits: bool,
    kickoff: bool,
    decision_id: Option<i64>,
    uncovered: String,
    unsettled: String,
    owner_note: String,
    created_at: i64,
    updated_at: i64,
}

#[derive(sqlx::FromRow)]
struct TeamRow {
    department: String,
    position: i64,
    state: String,
    from_template: bool,
    why: String,
    owner_why: String,
    points: String,
    assignment: String,
    context: String,
    dismissed_at: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct TaskRow {
    position: i64,
    department: String,
    title: String,
    objective: String,
    done_when: String,
    size: String,
    after: String,
    task_id: Option<i64>,
    task_state: Option<String>,
    task_stage: Option<String>,
}

/// Settle a request's pending choices for the owner to their recommended option, as `by` decided.
async fn settle_pending(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    request_id: i64,
    by: &str,
    except: &[i64],
) -> Result<(), sqlx::Error> {
    let now = now_ms();
    sqlx::query(
        "UPDATE decisions SET state = 'decided', decided_by = ?2, updated_at = ?3,
           chosen = (SELECT o.id FROM decision_options o WHERE o.decision_id = decisions.id
                     ORDER BY o.recommended DESC, o.id LIMIT 1)
         WHERE request_id = ?1 AND purpose = 'behalf' AND state <> 'decided'
           AND id NOT IN (SELECT value FROM json_each(?4))
           AND NOT EXISTS (SELECT 1 FROM decisions n WHERE n.previous_id = decisions.id)",
    )
    .bind(request_id)
    .bind(by)
    .bind(now)
    .bind(serde_json::to_string(except).unwrap_or_else(|_| "[]".into()))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// File a plan's stored tasks and link them to it.
async fn file_plan_tasks(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    project: i64,
    request_id: i64,
    plan: i64,
    manual: bool,
) -> Result<Vec<i64>, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct Piece {
        position: i64,
        department: String,
        title: String,
        objective: String,
        done_when: String,
        size: String,
        after: String,
        gives: String,
        value: String,
    }
    let pieces: Vec<Piece> = sqlx::query_as(
        "SELECT position, department, title, objective, done_when, size, after, gives, value FROM direction_tasks
         WHERE plan_id = ? ORDER BY position",
    )
    .bind(plan)
    .fetch_all(&mut **tx)
    .await?;
    let owner_words: String = sqlx::query_scalar("SELECT original FROM requests WHERE id = ?")
        .bind(request_id)
        .fetch_one(&mut **tx)
        .await?;
    let tasks: Vec<NewTask> = pieces
        .iter()
        .map(|p| NewTask {
            title: p.title.clone(),
            objective: p.objective.clone(),
            done_when: p.done_when.clone(),
            size: p.size.clone(),
            department: p.department.clone(),
            after_tasks: Vec::new(),
            after_new: p
                .after
                .split_whitespace()
                .filter_map(|n| n.parse().ok())
                .collect(),
            owner_summary: p.gives.clone(),
            value: p.value.clone(),
        })
        .collect();
    let filing = Filing {
        project,
        owner_words: &owner_words,
        manual,
        created_by: "direction",
        request_id: Some(request_id),
        now: now_ms(),
    };
    let ids = insert_tasks(tx, &filing, &tasks).await?;
    for (piece, id) in pieces.iter().zip(&ids) {
        sqlx::query("UPDATE direction_tasks SET task_id = ? WHERE plan_id = ? AND position = ?")
            .bind(id)
            .bind(plan)
            .bind(piece.position)
            .execute(&mut **tx)
            .await?;
    }
    Ok(ids)
}

impl DirectionStore for Sqlite {
    async fn enqueue(
        &self,
        request_id: i64,
        kind: &str,
        note: &str,
        decision: Option<i64>,
    ) -> Result<i64, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let id = enqueue_in(&mut tx, request_id, kind, note, decision).await?;
        tx.commit().await?;
        Ok(id)
    }

    async fn pending_projects(&self) -> Result<Vec<i64>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT DISTINCT r.project_id FROM direction_jobs j JOIN requests r ON r.id = j.request_id
             WHERE j.done_at IS NULL ORDER BY r.project_id",
        )
        .fetch_all(&self.pool)
        .await
    }

    async fn next_job(&self, project: i64) -> Result<Option<Job>, sqlx::Error> {
        sqlx::query_as(
            "SELECT j.id, j.request_id, r.number, j.kind, j.note, j.decision_id, j.attempts
             FROM direction_jobs j JOIN requests r ON r.id = j.request_id
             WHERE r.project_id = ? AND j.done_at IS NULL ORDER BY j.id LIMIT 1",
        )
        .bind(project)
        .fetch_optional(&self.pool)
        .await
    }

    async fn pending_jobs(&self, request_id: i64) -> Result<Vec<(i64, String)>, sqlx::Error> {
        sqlx::query_as("SELECT id, note FROM direction_jobs WHERE request_id = ? AND done_at IS NULL ORDER BY id")
            .bind(request_id)
            .fetch_all(&self.pool)
            .await
    }

    async fn request_number(&self, request_id: i64) -> Result<Option<(i64, i64)>, sqlx::Error> {
        sqlx::query_as("SELECT project_id, number FROM requests WHERE id = ?")
            .bind(request_id)
            .fetch_optional(&self.pool)
            .await
    }

    async fn count_attempt(&self, job: i64) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "UPDATE direction_jobs SET attempts = attempts + 1 WHERE id = ? RETURNING attempts",
        )
        .bind(job)
        .fetch_one(&self.pool)
        .await
    }

    async fn finish_jobs(&self, request_id: i64, last: i64) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE direction_jobs SET done_at = ? WHERE request_id = ? AND done_at IS NULL AND id <= ?")
            .bind(now_ms())
            .bind(request_id)
            .bind(last)
            .execute(&self.pool)
            .await
            .map(|_| ())
    }

    async fn veto_request(&self, request_id: i64, last: i64) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "UPDATE requests SET vetoed = 1
             WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM direction_plans p WHERE p.request_id = ?1)",
        )
        .bind(request_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE direction_jobs SET done_at = ? WHERE request_id = ? AND done_at IS NULL AND id <= ?")
            .bind(now_ms())
            .bind(request_id)
            .bind(last)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    async fn plan_vetoed_again(&self, project: Option<i64>) -> Result<Vec<i64>, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let stopped: Vec<(i64, i64)> = sqlx::query_as(
            "UPDATE requests SET vetoed = 0 WHERE vetoed = 1 AND (?1 IS NULL OR project_id = ?1)
             RETURNING id, project_id",
        )
        .bind(project)
        .fetch_all(&mut *tx)
        .await?;
        for (id, _) in &stopped {
            enqueue_in(&mut tx, *id, "plan", "", None).await?;
        }
        tx.commit().await?;
        let projects: std::collections::BTreeSet<i64> = stopped.iter().map(|(_, p)| *p).collect();
        Ok(projects.into_iter().collect())
    }

    async fn set_fallback(
        &self,
        request_id: i64,
        kind: &str,
        model: &str,
        reason: &str,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let set = sqlx::query(
            "UPDATE requests SET fallback = ?, fallback_model = ?, fallback_reason = ? WHERE id = ? AND fallback = ''",
        )
        .bind(kind)
        .bind(model)
        .bind(reason)
        .bind(request_id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            > 0;
        tx.commit().await?;
        Ok(set)
    }

    async fn direction_input(
        &self,
        project: i64,
        number: i64,
    ) -> Result<Option<DirectionInput>, sqlx::Error> {
        let Some(request) = self.request(project, number).await? else {
            return Ok(None);
        };
        let terms: Vec<Term> = request
            .terms
            .iter()
            .map(|t| Term {
                term: t.term.clone(),
                meaning: t.meaning.clone(),
                ..Default::default()
            })
            .collect();
        let departments = self.departments(project, Some(number)).await?;
        let exposed = self.project_exposed(project).await?;
        let fixed: Vec<(String, String, String, String)> = sqlx::query_as(
            "SELECT d.title, coalesce(o.label, ''), d.comment, coalesce(o.note, '')
             FROM decisions d LEFT JOIN decision_options o ON o.id = d.chosen
             WHERE d.request_id = ? AND d.purpose = 'behalf' AND d.state = 'decided' AND d.decided_by = 'owner'
               AND NOT EXISTS (SELECT 1 FROM decisions n WHERE n.previous_id = d.id)
             ORDER BY d.id",
        )
        .bind(request.summary.id)
        .fetch_all(&self.pool)
        .await?;
        let fixed = fixed
            .into_iter()
            .map(|(title, chosen, comment, note)| Fixed {
                title,
                chosen,
                notes: [comment.trim(), note.trim()]
                    .iter()
                    .filter(|s| !s.is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join("; "),
            })
            .collect();
        let current = self.plan_view(project, number).await?;
        // The requests this one refers to, by their codes (R-12).
        let refs: Vec<i64> = request
            .refers_to
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .filter_map(|w| w.strip_prefix("R-").and_then(|n| n.parse().ok()))
            .collect();
        let earlier: Vec<(i64, String)> = if refs.is_empty() {
            Vec::new()
        } else {
            sqlx::query_as(
                "SELECT r.number, p.summary FROM requests r JOIN direction_plans p ON p.request_id = r.id
                 WHERE r.project_id = ? AND r.number IN (SELECT value FROM json_each(?))
                   AND p.version = (SELECT max(version) FROM direction_plans WHERE request_id = r.id)
                 ORDER BY r.number",
            )
            .bind(project)
            .bind(serde_json::to_string(&refs).unwrap_or_else(|_| "[]".into()))
            .fetch_all(&self.pool)
            .await?
        };
        Ok(Some(DirectionInput {
            request,
            terms,
            departments,
            exposed,
            fixed,
            current,
            earlier: earlier
                .into_iter()
                .map(|(n, s)| format!("R-{n}: {s}"))
                .collect(),
        }))
    }

    async fn size_costs(&self, project: i64) -> Result<Vec<(bool, String, f64)>, sqlx::Error> {
        let since = now_ms() - 90 * 24 * 3_600_000;
        sqlx::query_as(
            "SELECT t.project_id = ?1, t.size, TOTAL(r.cost_usd) FROM tasks t
             JOIN runs r ON r.task_id = t.id OR r.task_id IN (SELECT c.id FROM tasks c WHERE c.parent_id = t.id)
             WHERE t.parent_id IS NULL AND t.state = 'done' AND t.state_changed_at >= ?2 GROUP BY t.id",
        )
        .bind(project)
        .bind(since)
        .fetch_all(&self.pool)
        .await
    }

    async fn request_spend(&self, request_id: i64) -> Result<f64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT TOTAL(cost_usd) FROM runs
             WHERE request_id = ?1 OR task_id IN (SELECT id FROM tasks WHERE request_id = ?1)",
        )
        .bind(request_id)
        .fetch_one(&self.pool)
        .await
    }

    async fn save_plan(&self, new: NewPlan<'_>) -> Result<Saved, sqlx::Error> {
        let now = now_ms();
        let r = new.request;
        let p = new.plan;
        let request_id = r.summary.id;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let previous: Option<(i64, i64, String)> = sqlx::query_as(
            "SELECT id, version, state FROM direction_plans WHERE request_id = ? ORDER BY version DESC LIMIT 1",
        )
        .bind(request_id)
        .fetch_optional(&mut *tx)
        .await?;
        let mut saved = Saved::default();
        if let Some((prev, ..)) = &previous {
            sqlx::query(
                "UPDATE direction_plans SET state = 'superseded', updated_at = ? WHERE id = ?",
            )
            .bind(now)
            .bind(prev)
            .execute(&mut *tx)
            .await?;
            // Work that has not started is replaced; what runs or is done stays, and a piece whose head already wrote
            // its work orders, or asked other departments, has started, with its orders and the pieces it asked for.
            // Same change as the owner's.
            saved.cancelled = sqlx::query_scalar(
                "UPDATE tasks SET state = 'cancelled', updated_at = ?1, state_changed_at = ?1, blocked_by_decision = NULL
                 WHERE request_id = ?2 AND state IN ('todo', 'paused') AND stage NOT IN ('ordered', 'asked')
                   AND integration NOT IN ('pending', 'failed')
                   AND NOT EXISTS (SELECT 1 FROM tasks p WHERE p.id = tasks.parent_id AND p.stage = 'ordered'
                                   AND p.state NOT IN ('done', 'cancelled'))
                   AND NOT EXISTS (SELECT 1 FROM board_posts a JOIN tasks k ON k.id = a.from_piece
                                   WHERE a.kind = 'ask' AND a.for_piece = tasks.id
                                     AND k.state NOT IN ('done', 'cancelled'))
                 RETURNING id",
            )
            .bind(now)
            .bind(request_id)
            .fetch_all(&mut *tx)
            .await?;
            // The pieces a cancelled piece asked for go with it.
            let asked = crate::board::cancel_asked(&mut tx, &saved.cancelled, now).await?;
            saved.cancelled.extend(asked.pieces);
            saved.stopped = asked.working;
            let before: Vec<String> = sqlx::query_scalar(
                "SELECT department FROM direction_team WHERE plan_id = ? AND state = 'convened' ORDER BY position",
            )
            .bind(prev)
            .fetch_all(&mut *tx)
            .await?;
            saved.released = before
                .into_iter()
                .filter(|d| !p.convened().any(|m| &m.department == d))
                .collect();
        }
        let version = previous.as_ref().map(|p| p.1 + 1).unwrap_or(1);
        let e = new.estimate;
        let kickoff = new.state == "kickoff";
        let plan_id: i64 = sqlx::query_scalar(
            "INSERT INTO direction_plans(request_id, version, state, size, types, criticality, template, coordination,
               council_rounds, consulted, needs_owner, summary, owner_summary, estimate_usd, spent_usd, estimate_basis,
               week_budget_usd, week_pct, week_used_pct, week_left_pct, fits, kickoff, uncovered, unsettled,
               owner_note, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(request_id)
        .bind(version)
        .bind(new.state)
        .bind(&p.size)
        .bind(p.types.join(" "))
        .bind(&p.criticality)
        .bind(&p.template)
        .bind(&p.coordination)
        .bind(new.council_rounds)
        .bind(new.consulted)
        .bind(p.owner_level())
        .bind(&p.summary)
        .bind(&p.owner_summary)
        .bind(e.usd.max(0.0))
        .bind(e.spent_usd)
        .bind(&e.basis)
        .bind(e.week_budget_usd)
        .bind(e.week_pct)
        .bind(e.used_pct)
        .bind(e.left_pct)
        .bind(e.fits)
        .bind(kickoff)
        .bind(p.uncovered.join(" "))
        .bind(p.unsettled.join("\n"))
        .bind(new.owner_note)
        .bind(now)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        // A saved plan means the request passed the gate of vetoes.
        sqlx::query("UPDATE requests SET vetoed = 0 WHERE id = ? AND vetoed = 1")
            .bind(request_id)
            .execute(&mut *tx)
            .await?;
        for (i, m) in p.team.iter().enumerate() {
            sqlx::query(
                "INSERT INTO direction_team(plan_id, department, position, state, from_template, why, owner_why, points,
                   assignment, context)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(plan_id)
            .bind(&m.department)
            .bind(i as i64 + 1)
            .bind(&m.state)
            .bind(m.from_template)
            .bind(&m.why)
            .bind(&m.owner_why)
            .bind(m.points.join(" "))
            .bind(&m.assignment)
            .bind(&m.context)
            .execute(&mut *tx)
            .await?;
        }
        for (i, (t, filed)) in p.tasks.iter().zip(new.tasks).enumerate() {
            sqlx::query(
                "INSERT INTO direction_tasks(plan_id, position, department, title, objective, done_when, size, after, gives, value)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(plan_id)
            .bind(i as i64 + 1)
            .bind(&t.department)
            .bind(&filed.title)
            .bind(&filed.objective)
            .bind(&filed.done_when)
            .bind(&t.size)
            .bind(
                t.after
                    .iter()
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
            )
            .bind(&t.gives)
            .bind(&t.value)
            .execute(&mut *tx)
            .await?;
        }
        for c in new.council {
            sqlx::query(
                "INSERT INTO direction_council(plan_id, round, department, agreed, objection, evidence, change, ruling,
                   reason)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(plan_id)
            .bind(c.round)
            .bind(&c.department)
            .bind(c.agreed)
            .bind(&c.objection)
            .bind(&c.evidence)
            .bind(&c.change)
            .bind(&c.ruling)
            .bind(&c.reason)
            .execute(&mut *tx)
            .await?;
        }
        for c in new.consults {
            sqlx::query(
                "INSERT INTO direction_consults(plan_id, department, specialty, question, answer, evidence)
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(plan_id)
            .bind(&c.department)
            .bind(&c.specialty)
            .bind(&c.question)
            .bind(&c.answer)
            .bind(&c.evidence)
            .execute(&mut *tx)
            .await?;
        }
        // Every decision of the request sits in one group, «R-n <the owner's title>».
        let group = format!("{} {}", r.summary.code, r.summary.owner_title.trim());
        for b in &p.decisions {
            // An earlier choice of Rumbo's with the same title gets a new round; the owner's own are never asked again.
            let earlier: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM decisions d WHERE request_id = ? AND purpose = 'behalf'
                   AND lower(trim(title)) = lower(trim(?)) AND coalesce(decided_by, '') <> 'owner'
                   AND NOT EXISTS (SELECT 1 FROM decisions n WHERE n.previous_id = d.id)
                 ORDER BY id DESC LIMIT 1",
            )
            .bind(request_id)
            .bind(&b.decision.title)
            .fetch_optional(&mut *tx)
            .await?;
            let d = NewDecision {
                group: group.clone(),
                iterates: earlier,
                request_id: Some(request_id),
                purpose: "behalf".into(),
                asked_by: "direction".into(),
                decided: (new.autopilot && !b.owner_level).then_some(0),
                ..b.decision.clone()
            };
            saved
                .behalf
                .push(insert_decision(&mut tx, new.project, &d, now).await?);
        }
        // Choices of the earlier plan that this one no longer asks are settled as Rumbo proposed them.
        settle_pending(&mut tx, request_id, "murmuria", &saved.behalf).await?;
        if kickoff {
            let previous_kickoff: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM decisions d WHERE request_id = ? AND purpose = 'kickoff'
                   AND NOT EXISTS (SELECT 1 FROM decisions n WHERE n.previous_id = d.id)
                 ORDER BY id DESC LIMIT 1",
            )
            .bind(request_id)
            .fetch_optional(&mut *tx)
            .await?;
            let lang = r.language.as_str();
            let say = |en: &str, es: &str| super::plan::owner_text(lang, en, es);
            let d = NewDecision {
                title: r.summary.owner_title.clone(),
                summary: p.owner_summary.clone(),
                context: p.owner_summary.clone(),
                kind: if e.fits { "process" } else { "cost" }.into(),
                recommendation: if e.fits {
                    say(
                        "The plan covers every point of the request within the week's usage.",
                        "El plan cubre todos los puntos del encargo dentro del uso de la semana.",
                    )
                } else {
                    say(
                        "It goes beyond what is left of the week: going ahead now spends next week's margin.",
                        "Se pasa de lo que queda de semana: seguir ahora gasta el margen de la próxima.",
                    )
                },
                group: group.clone(),
                iterates: previous_kickoff,
                asked_by: "direction".into(),
                request_id: Some(request_id),
                purpose: "kickoff".into(),
                options: vec![
                    NewOption {
                        label: say("Go ahead", "Adelante"),
                        summary: say(
                            "The team starts on the plan.",
                            "El equipo empieza con el plan.",
                        ),
                        recommended: true,
                        effect: "go".into(),
                        ..Default::default()
                    },
                    NewOption {
                        label: say("Do not go on", "No seguir"),
                        summary: say(
                            "Nothing is spent on this request.",
                            "No se gasta nada en este encargo.",
                        ),
                        effect: "dropped".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            };
            let id = insert_decision(&mut tx, new.project, &d, now).await?;
            sqlx::query("UPDATE direction_plans SET decision_id = ? WHERE id = ?")
                .bind(id)
                .bind(plan_id)
                .execute(&mut *tx)
                .await?;
            saved.decision_id = Some(id);
        } else {
            saved.filed = file_plan_tasks(&mut tx, new.project, request_id, plan_id, false).await?;
        }
        if let Some(last) = new.last_job {
            sqlx::query("UPDATE direction_jobs SET done_at = ? WHERE request_id = ? AND done_at IS NULL AND id <= ?")
                .bind(now)
                .bind(request_id)
                .bind(last)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        saved.plan_id = plan_id;
        saved.version = version;
        Ok(saved)
    }

    async fn go_ahead(&self, plan: i64) -> Result<Option<Vec<i64>>, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let found: Option<i64> = sqlx::query_scalar(
            "UPDATE direction_plans SET state = 'filed', updated_at = ? WHERE id = ? AND state = 'kickoff'
             RETURNING request_id",
        )
        .bind(now_ms())
        .bind(plan)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(request_id) = found else {
            return Ok(None);
        };
        let project: i64 = sqlx::query_scalar("SELECT project_id FROM requests WHERE id = ?")
            .bind(request_id)
            .fetch_one(&mut *tx)
            .await?;
        let ids = file_plan_tasks(&mut tx, project, request_id, plan, false).await?;
        // Going ahead accepts the choices the plan proposed and the owner left as they were.
        settle_pending(&mut tx, request_id, "owner", &[]).await?;
        tx.commit().await?;
        Ok(Some(ids))
    }

    async fn drop_plan(&self, plan: i64) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let request: Option<i64> = sqlx::query_scalar(
            "UPDATE direction_plans SET state = 'dropped', updated_at = ? WHERE id = ? AND state = 'kickoff'
             RETURNING request_id",
        )
        .bind(now_ms())
        .bind(plan)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(r) = request {
            settle_pending(&mut tx, r, "murmuria", &[]).await?;
            sqlx::query(
                "UPDATE direction_team SET state = 'dismissed', dismissed_at = ? WHERE plan_id = ? AND state = 'convened'",
            )
            .bind(now_ms())
            .bind(plan)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(request.is_some())
    }

    async fn plan_view(&self, project: i64, number: i64) -> Result<Option<PlanView>, sqlx::Error> {
        let row: Option<PlanRow> = sqlx::query_as(
            "SELECT p.* FROM direction_plans p JOIN requests r ON r.id = p.request_id
             WHERE r.project_id = ? AND r.number = ? ORDER BY p.version DESC LIMIT 1",
        )
        .bind(project)
        .bind(number)
        .fetch_optional(&self.pool)
        .await?;
        let Some(p) = row else { return Ok(None) };
        let team: Vec<TeamRow> = sqlx::query_as(
            "SELECT department, position, state, from_template, why, owner_why, points, assignment, context,
                    dismissed_at
             FROM direction_team WHERE plan_id = ? ORDER BY position",
        )
        .bind(p.id)
        .fetch_all(&self.pool)
        .await?;
        let tasks: Vec<TaskRow> = sqlx::query_as(
            "SELECT d.position, d.department, d.title, d.objective, d.done_when, d.size, d.after, d.task_id,
                    t.state AS task_state,
                    -- Finished and waiting to be integrated is started work, like a piece waiting for its orders.
                    CASE WHEN t.integration IN ('pending', 'failed') AND t.state IN ('todo', 'paused')
                         THEN 'ordered' ELSE t.stage END AS task_stage
             FROM direction_tasks d LEFT JOIN tasks t ON t.id = d.task_id WHERE d.plan_id = ? ORDER BY d.position",
        )
        .bind(p.id)
        .fetch_all(&self.pool)
        .await?;
        let council: Vec<CouncilEntry> = sqlx::query_as(
            "SELECT round, department, agreed, objection, evidence, change, ruling, reason
             FROM direction_council WHERE plan_id = ? ORDER BY round, id",
        )
        .bind(p.id)
        .fetch_all(&self.pool)
        .await?;
        let consults: Vec<Consult> = sqlx::query_as(
            "SELECT department, specialty, question, answer, evidence FROM direction_consults WHERE plan_id = ?
             ORDER BY id",
        )
        .bind(p.id)
        .fetch_all(&self.pool)
        .await?;
        let decisions: Vec<BehalfView> = sqlx::query_as(
            "SELECT d.id, d.title, d.summary, d.state, d.decided_by, d.basis,
                    coalesce((SELECT label FROM decision_options WHERE id = d.chosen), '') AS chosen_label,
                    coalesce((SELECT label FROM decision_options WHERE decision_id = d.id
                              ORDER BY recommended DESC, id LIMIT 1), '') AS recommended_label,
                    (d.chosen IS NOT NULL AND d.chosen <> (SELECT id FROM decision_options WHERE decision_id = d.id
                              ORDER BY recommended DESC, id LIMIT 1)) AS revoked
             FROM decisions d WHERE d.request_id = ? AND d.purpose = 'behalf'
               AND NOT EXISTS (SELECT 1 FROM decisions n WHERE n.previous_id = d.id)
             ORDER BY d.id",
        )
        .bind(p.request_id)
        .fetch_all(&self.pool)
        .await?;
        let heads: Vec<(String, String, String, String)> = sqlx::query_as(
            "SELECT key, name, head, portrait FROM departments WHERE project_id IS NULL OR project_id = ?",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        let head = |k: &str| heads.iter().find(|h| h.0 == k);
        Ok(Some(PlanView {
            id: p.id,
            request_id: p.request_id,
            number,
            version: p.version,
            state: p.state,
            size: p.size,
            types: words(&p.types),
            criticality: p.criticality,
            template: p.template,
            coordination: p.coordination,
            council_rounds: p.council_rounds,
            consulted: p.consulted,
            needs_owner: p.needs_owner,
            summary: p.summary,
            owner_summary: p.owner_summary,
            estimate: PlanEstimate {
                usd: p.estimate_usd,
                spent_usd: p.spent_usd,
                basis: p.estimate_basis,
                week_budget_usd: p.week_budget_usd,
                week_pct: p.week_pct,
                used_pct: p.week_used_pct,
                left_pct: p.week_left_pct,
                fits: p.fits,
            },
            kickoff: p.kickoff,
            decision_id: p.decision_id,
            uncovered: words(&p.uncovered),
            unsettled: p
                .unsettled
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(str::to_owned)
                .collect(),
            owner_note: p.owner_note,
            team: team
                .into_iter()
                .map(|t| {
                    let h = head(&t.department);
                    PlanMember {
                        name: h
                            .map(|h| h.1.clone())
                            .unwrap_or_else(|| t.department.clone()),
                        head: h.map(|h| h.2.clone()).unwrap_or_default(),
                        portrait: h.map(|h| h.3.clone()).filter(|p| !p.is_empty()),
                        points: words(&t.points),
                        department: t.department,
                        position: t.position,
                        state: t.state,
                        from_template: t.from_template,
                        why: t.why,
                        owner_why: t.owner_why,
                        assignment: t.assignment,
                        context: t.context,
                        dismissed_at: t.dismissed_at,
                    }
                })
                .collect(),
            tasks: tasks
                .into_iter()
                .map(|t| PlannedTaskView {
                    after: t
                        .after
                        .split_whitespace()
                        .filter_map(|n| n.parse().ok())
                        .collect(),
                    position: t.position,
                    department: t.department,
                    title: t.title,
                    objective: t.objective,
                    done_when: t.done_when,
                    size: t.size,
                    task_id: t.task_id,
                    task_state: t.task_state,
                    task_stage: t.task_stage,
                })
                .collect(),
            council,
            consults,
            decisions,
            created_at: p.created_at,
            updated_at: p.updated_at,
        }))
    }

    async fn plan_of_decision(&self, decision: i64) -> Result<Option<i64>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT id FROM direction_plans WHERE decision_id = ? ORDER BY version DESC LIMIT 1",
        )
        .bind(decision)
        .fetch_optional(&self.pool)
        .await
    }

    async fn briefs(&self, project: i64) -> Result<HashMap<i64, DirectionBrief>, sqlx::Error> {
        #[allow(clippy::type_complexity)]
        let rows: Vec<(
            i64,
            i64,
            String,
            String,
            String,
            String,
            String,
            Option<f64>,
            bool,
            Option<i64>,
            String,
            Option<String>,
            i64,
            i64,
        )> = sqlx::query_as(
            "SELECT p.request_id, p.version, p.state, p.size, p.types, p.coordination, p.template, p.week_pct, p.fits,
                    CASE WHEN p.state = 'kickoff' THEN p.decision_id END, p.owner_summary,
                    (SELECT group_concat(department, ' ') FROM
                       (SELECT department FROM direction_team
                        WHERE plan_id = p.id AND state IN ('convened', 'dismissed') ORDER BY position)),
                    (SELECT count(*) FROM direction_tasks d LEFT JOIN tasks t ON t.id = d.task_id
                     WHERE d.plan_id = p.id AND coalesce(t.state, '') <> 'cancelled'),
                    (SELECT count(*) FROM direction_tasks d JOIN tasks t ON t.id = d.task_id
                     WHERE d.plan_id = p.id AND t.state = 'done')
             FROM direction_plans p JOIN requests r ON r.id = p.request_id
             WHERE r.project_id = ? AND p.version = (SELECT max(version) FROM direction_plans WHERE request_id = p.request_id)",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                (
                    r.0,
                    DirectionBrief {
                        version: r.1,
                        state: r.2,
                        size: r.3,
                        types: words(&r.4),
                        coordination: r.5,
                        template: r.6,
                        week_pct: r.7,
                        fits: r.8,
                        kickoff_decision: r.9,
                        owner_summary: r.10,
                        departments: words(r.11.as_deref().unwrap_or_default()),
                        task_count: r.12,
                        tasks_done: r.13,
                    },
                )
            })
            .collect())
    }

    async fn plan_lines(&self, project: i64, limit: i64) -> Result<Vec<String>, sqlx::Error> {
        let rows: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT r.number,
                    CASE
                      WHEN EXISTS (SELECT 1 FROM direction_jobs j WHERE j.request_id = r.id AND j.done_at IS NULL)
                        THEN CASE WHEN p.id IS NULL THEN 'planning' ELSE 'replanning' END
                      WHEN r.vetoed = 1 THEN 'vetoed'
                      ELSE coalesce(p.state, r.state)
                    END,
                    coalesce(p.summary, '')
             FROM requests r
             LEFT JOIN direction_plans p ON p.request_id = r.id
               AND p.version = (SELECT max(version) FROM direction_plans WHERE request_id = r.id)
             WHERE r.project_id = ? ORDER BY r.number DESC LIMIT ?",
        )
        .bind(project)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .rev()
            .map(|(n, state, summary)| {
                let summary = summary.split_whitespace().collect::<Vec<_>>().join(" ");
                if summary.is_empty() {
                    format!("- request R-{n} [{state}]")
                } else {
                    format!("- request R-{n} [{state}] Project direction: {summary}")
                }
            })
            .collect())
    }

    async fn after_task(&self, task: i64) -> Result<Option<AfterTask>, sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let found: Option<AfterTask> = sqlx::query_as(
            "SELECT p.id AS plan_id, p.version, r.project_id AS project, r.id AS request_id, r.number, r.owner_title,
                    p.estimate_usd, p.over_warned
             FROM direction_tasks d JOIN direction_plans p ON p.id = d.plan_id JOIN requests r ON r.id = p.request_id
             WHERE d.task_id = ? AND p.state IN ('filed', 'fallback', 'done')
             ORDER BY p.version DESC LIMIT 1",
        )
        .bind(task)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(mut found) = found else {
            return Ok(None);
        };
        let plan = found.plan_id;
        let all_done: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS (SELECT 1 FROM direction_tasks d JOIN tasks t ON t.id = d.task_id
                                WHERE d.plan_id = ? AND t.state NOT IN ('done', 'cancelled'))",
        )
        .bind(plan)
        .fetch_one(&mut *tx)
        .await?;
        // A head whose tasks are all finished is released; when the whole plan is, every head is.
        let mut released: Vec<String> = sqlx::query_scalar(
            "UPDATE direction_team SET state = 'dismissed', dismissed_at = ?2
             WHERE plan_id = ?1 AND state = 'convened'
               AND (?3 OR (EXISTS (SELECT 1 FROM direction_tasks d WHERE d.plan_id = ?1
                                    AND d.department = direction_team.department AND d.task_id IS NOT NULL)
                           AND NOT EXISTS (SELECT 1 FROM direction_tasks d JOIN tasks t ON t.id = d.task_id
                                           WHERE d.plan_id = ?1 AND t.state NOT IN ('done', 'cancelled')
                                             AND d.department = direction_team.department)))
             RETURNING department",
        )
        .bind(plan)
        .bind(now)
        .bind(all_done)
        .fetch_all(&mut *tx)
        .await?;
        released.sort();
        if all_done {
            sqlx::query("UPDATE direction_plans SET state = 'done', updated_at = ? WHERE id = ? AND state <> 'done'")
                .bind(now)
                .bind(plan)
                .execute(&mut *tx)
                .await?;
        }
        let remaining: Vec<String> = sqlx::query_scalar(
            "SELECT d.size FROM direction_tasks d JOIN tasks t ON t.id = d.task_id
             WHERE d.plan_id = ? AND t.state NOT IN ('done', 'cancelled') ORDER BY d.position",
        )
        .bind(plan)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        found.released = released;
        found.all_done = all_done;
        found.remaining = remaining;
        Ok(Some(found))
    }

    async fn warn_over(&self, plan: i64) -> Result<bool, sqlx::Error> {
        Ok(sqlx::query(
            "UPDATE direction_plans SET over_warned = 1 WHERE id = ? AND over_warned = 0",
        )
        .bind(plan)
        .execute(&self.pool)
        .await?
        .rows_affected()
            == 1)
    }
}
