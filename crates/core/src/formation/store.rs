//! The formations in the database: the starlings of an order (`order_members`), the moves up a model tier, what a
//! review must not reopen, the head's ruling at the round cap and a change parked while the owner decides.

use std::collections::BTreeMap;
use std::future::Future;

use super::brakes::{MAX_SETTLED_BLOCK, NewFinding, Ruling, Settled, SettledKind};
use super::prompt::Verdict;
use super::refusal::Refusal;
use super::{Member, MemberKind, MemberPatch, MemberState, NewMember};
use crate::db::{Sqlite, now_ms};
use crate::work::{NewDecision, Task, insert_decision};

#[derive(sqlx::FromRow)]
struct MemberRow {
    task_id: i64,
    slot: i64,
    kind: String,
    model: String,
    first_model: String,
    title: String,
    brief: String,
    files: String,
    state: String,
    rounds: i64,
    turns: i64,
    summary: String,
    checks: String,
    commit_message: String,
    delivery: String,
    rebuttal: String,
    handoff: String,
    shared: String,
    faults: i64,
    patch: String,
    note: String,
    rerouted_from: String,
    reroute_reason: String,
}

impl From<MemberRow> for Member {
    fn from(r: MemberRow) -> Self {
        Self {
            task_id: r.task_id,
            slot: r.slot,
            kind: MemberKind::parse(&r.kind).unwrap_or_default(),
            model: r.model,
            first_model: r.first_model,
            title: r.title,
            brief: r.brief,
            files: r
                .files
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect(),
            state: MemberState::parse(&r.state).unwrap_or_default(),
            rounds: r.rounds,
            turns: r.turns,
            summary: r.summary,
            checks: r.checks,
            commit_message: r.commit_message,
            delivery: r.delivery,
            rebuttal: r.rebuttal,
            handoff: r.handoff,
            shared: serde_json::from_str(&r.shared).unwrap_or_default(),
            faults: r.faults,
            patch: r.patch,
            note: r.note,
            rerouted_from: r.rerouted_from,
            reroute_reason: r.reroute_reason,
        }
    }
}

/// The columns of [`MemberRow`] (a literal, for `concat!`).
macro_rules! member_columns {
    () => {
        "task_id, slot, kind, model, first_model, title, brief, files, state, rounds, turns, summary, checks,
         commit_message, delivery, rebuttal, handoff, shared, faults, patch, note, rerouted_from, reroute_reason"
    };
}

/// What the head ruled after a debate: the ruling, the dissent and the seat that builds it.
pub struct DebateRuled<'a> {
    pub ruling: &'a str,
    pub dissent: &'a str,
    pub kept_slot: i64,
}

/// A chorus keeps one attempt: the kept seat, what changes in each seat (the kept one's state, the others' states,
/// counts, notes and changes) and the phase the order goes on in.
pub struct KeepAttempt<'a> {
    pub slot: i64,
    pub seats: Vec<(i64, MemberPatch)>,
    pub phase: Option<&'a str>,
}

/// One seat's [`MemberPatch`], on the pool or inside a transaction.
async fn update_member<'e, E>(
    db: E,
    task: i64,
    slot: i64,
    p: MemberPatch,
) -> Result<Option<Member>, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let row: Option<MemberRow> = sqlx::query_as(concat!(
        "UPDATE order_members SET
           state = coalesce(?3, state), rounds = coalesce(?4, rounds), turns = coalesce(?5, turns),
           summary = coalesce(?6, summary), checks = coalesce(?7, checks),
           commit_message = coalesce(?8, commit_message), delivery = coalesce(?9, delivery),
           rebuttal = coalesce(?10, rebuttal), handoff = coalesce(?11, handoff), shared = coalesce(?12, shared),
           faults = coalesce(?13, faults), patch = coalesce(?14, patch), note = coalesce(?15, note),
           updated_at = ?16
         WHERE task_id = ?1 AND slot = ?2 RETURNING ",
        member_columns!()
    ))
    .bind(task)
    .bind(slot)
    .bind(p.state.map(MemberState::as_str))
    .bind(p.rounds)
    .bind(p.turns)
    .bind(p.summary)
    .bind(p.checks)
    .bind(p.commit_message)
    .bind(p.delivery)
    .bind(p.rebuttal)
    .bind(p.handoff)
    .bind(p.shared.as_ref().map(json_map))
    .bind(p.faults)
    .bind(p.patch)
    .bind(p.note)
    .bind(now_ms())
    .fetch_optional(db)
    .await?;
    Ok(row.map(Member::from))
}

fn json_map(m: &BTreeMap<String, String>) -> String {
    serde_json::to_string(m).unwrap_or_else(|_| "{}".into())
}

pub trait FormationStore: Clone + Send + Sync + 'static {
    /// The order's starlings, by slot.
    fn members(&self, task: i64) -> impl Future<Output = Result<Vec<Member>, sqlx::Error>> + Send;
    /// Seat the order's starlings, each on its first model; a seat already taken keeps what it has, so a second
    /// call changes nothing. Returns every member.
    fn seat_members(
        &self,
        task: i64,
        seats: &[NewMember],
    ) -> impl Future<Output = Result<Vec<Member>, sqlx::Error>> + Send;
    fn patch_member(
        &self,
        task: i64,
        slot: i64,
        p: MemberPatch,
    ) -> impl Future<Output = Result<Option<Member>, sqlx::Error>> + Send;
    /// A starling moves up to a more capable model, in one transaction: its seat's model, a line in the order's
    /// note («escalated from → to: why») and an `escalated` event in the order's history.
    fn escalate(
        &self,
        task: i64,
        slot: i64,
        from: &str,
        to: &str,
        why: &str,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// A starling a restricted model refused moves to an unrestricted one, in one transaction: its seat (taken now
    /// if it had none, as `seat` says) on `to` with the model it was moved off and why, a line in the order's note
    /// («refused by from: moved to to») and a `rerouted` event in the order's history.
    fn reroute(
        &self,
        task: i64,
        seat: &NewMember,
        from: &str,
        why: &str,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// Add a line to the order's note, unless it is there already.
    fn note_order(
        &self,
        task: i64,
        line: &str,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// What a review of the order must not reopen: the debate's ruling, the head's settled choices for the order's
    /// batch, and the order's findings already fixed or left for later, newest first; at most
    /// [`MAX_SETTLED_BLOCK`].
    fn settled_for(
        &self,
        task: i64,
    ) -> impl Future<Output = Result<Vec<Settled>, sqlx::Error>> + Send;
    /// The head's ruling on an order at its cap, in one transaction. Autopilot: the decision is stored decided by
    /// Murmuria, and the verdict and its reason are set on the order; nothing waits. Manual: the decision is a hidden
    /// draft for the lead to write, and the order is blocked by it until the owner chooses. Returns its id.
    fn record_ruling(
        &self,
        task: &Task,
        r: &Ruling,
        reason: &str,
        manual: bool,
    ) -> impl Future<Output = Result<i64, sqlx::Error>> + Send;
    /// The owner chose on a ruling: the verdict and their note are set on the order and it goes back to the queue,
    /// only while it is still blocked by this decision. Returns the order then.
    fn apply_owner_ruling(
        &self,
        decision: i64,
        verdict: Verdict,
        note: &str,
    ) -> impl Future<Output = Result<Option<Task>, sqlx::Error>> + Send;
    /// The order a ruling decision is about.
    fn ruling_task_of(
        &self,
        decision: i64,
    ) -> impl Future<Output = Result<Option<i64>, sqlx::Error>> + Send;
    /// Keep a change out of the shared worktree while the owner decides: the patch and the linked repositories'
    /// patches. Empty ones clear it.
    fn park(
        &self,
        task: i64,
        patch: &str,
        shared: &BTreeMap<String, String>,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// The parked change, if any.
    fn parked(
        &self,
        task: i64,
    ) -> impl Future<Output = Result<(String, BTreeMap<String, String>), sqlx::Error>> + Send;
    /// A dropped order's change, clipped, so nothing is lost without a trace.
    fn set_dropped_patch(
        &self,
        task: i64,
        patch: &str,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// Where the order stands in its formation (`''` from the start, `ruling` at the round cap), so a restart
    /// resumes it there.
    fn set_phase(
        &self,
        task: i64,
        phase: &str,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// The commit of the piece's worktree the order's parts start from, so a restart starts them there again.
    fn set_start_sha(
        &self,
        task: i64,
        sha: &str,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// A chorus member examined another's attempt, in one transaction: the pair, never examined again, and the
    /// faults it found after the brakes (a serious one is proven).
    fn add_faults(
        &self,
        task: i64,
        candidate: i64,
        examiner: i64,
        faults: &[NewFinding],
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// The pairs already examined: (candidate, examiner).
    fn exams_done(
        &self,
        task: i64,
    ) -> impl Future<Output = Result<Vec<(i64, i64)>, sqlx::Error>> + Send;
    /// The faults found in one attempt: (severity, text, proven), oldest first.
    fn faults_of(
        &self,
        task: i64,
        candidate: i64,
    ) -> impl Future<Output = Result<Vec<(String, String, bool)>, sqlx::Error>> + Send;
    /// What a seat's own starling runs cost, in USD.
    fn member_cost(
        &self,
        task: i64,
        slot: i64,
    ) -> impl Future<Output = Result<f64, sqlx::Error>> + Send;
    /// The chorus kept one attempt, in one transaction: the kept seat, every seat's new state, count, note and change,
    /// and the phase the order goes on in, so a restart past this point never picks again.
    fn keep_attempt(
        &self,
        task: i64,
        keep: KeepAttempt<'_>,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// The head's ruling on a debate, in one transaction: what it ruled, the dissent and the seat that builds it are
    /// stored with the order, and the ruling is recorded as a decision, so a restart never finds one without the
    /// other. Autopilot: the decision is stored decided by Murmuria; the order goes on. Manual: a hidden draft for the
    /// lead to write, with the order blocked by it until the owner chooses ([`Self::apply_owner_ruling`]). Returns
    /// its id.
    fn record_debate(
        &self,
        task: &Task,
        r: &Ruling,
        ruled: &DebateRuled<'_>,
        manual: bool,
    ) -> impl Future<Output = Result<i64, sqlx::Error>> + Send;
    /// A restricted model refused a part and the owner chooses what to do with it, in one transaction: the decision
    /// (a hidden draft for the lead to write, about this order), the order blocked by it and the refusal kept on the
    /// order. A part refused while another's question is still open asks nothing new: the order stays blocked by the
    /// decision already asked. Returns the decision's id.
    fn ask_refusal(
        &self,
        task: &Task,
        d: NewDecision,
        r: Refusal,
    ) -> impl Future<Output = Result<i64, sqlx::Error>> + Send;
    /// The refusal a decision asks about, when it is the one its order waits on.
    fn refusal_of(
        &self,
        decision: i64,
    ) -> impl Future<Output = Result<Option<Refusal>, sqlx::Error>> + Send;
    /// The owner agreed to move the refused part, in one transaction: the refusal is marked agreed and the order goes
    /// back to the queue, only while it is still blocked by this decision. Returns the order then.
    fn approve_refusal(
        &self,
        decision: i64,
    ) -> impl Future<Output = Result<Option<Task>, sqlx::Error>> + Send;
    /// The verdict the order was waiting on is applied: it is cleared, so a restart does not apply it again.
    fn clear_verdict(&self, task: i64) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
}

/// A decision hidden as a draft for the lead to write for the owner (`crate::drafts`), with the order blocked by it
/// from start to finish.
async fn hide_and_block(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    task: i64,
    decision: i64,
    draft: &crate::drafts::DecisionDraft,
    now: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE decisions SET weight = 'blocking', drafting = 1, draft = ? WHERE id = ?")
        .bind(serde_json::to_string(draft).unwrap_or_default())
        .bind(decision)
        .execute(&mut **tx)
        .await?;
    block_on(tx, task, decision, now).await
}

/// The order waits for the owner's answer to this decision.
async fn block_on(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    task: i64,
    decision: i64,
    now: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE tasks SET state = 'blocked', stage = 'blocked', blocked_by_decision = ?1, waiting_for = '',
           state_changed_at = CASE WHEN state = 'blocked' THEN state_changed_at ELSE ?2 END, updated_at = ?2
         WHERE id = ?3",
    )
    .bind(decision)
    .bind(now)
    .bind(task)
    .execute(&mut **tx)
    .await
    .map(|_| ())
}

/// A ruling decision inserted with why it is asked and what it improves; in manual mode a hidden draft for the lead
/// to write, with the order blocked by it. Returns its id.
async fn insert_ruling(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    task: &Task,
    r: &Ruling,
    manual: bool,
    now: i64,
) -> Result<i64, sqlx::Error> {
    let mut d = r.decision.clone();
    if manual {
        d.decided = None;
    }
    let id = insert_decision(tx, task.project_id, &d, now).await?;
    sqlx::query("UPDATE decisions SET why = ?2, improves = ?3 WHERE id = ?1")
        .bind(id)
        .bind(r.why.trim())
        .bind(r.improves.trim())
        .execute(&mut **tx)
        .await?;
    if manual {
        let draft = crate::drafts::DecisionDraft {
            task_id: task.id,
            text: String::new(),
            decision: d,
            ruling: true,
            refusal: false,
            ..Default::default()
        };
        hide_and_block(tx, task.id, id, &draft, now).await?;
    }
    Ok(id)
}

impl FormationStore for Sqlite {
    async fn members(&self, task: i64) -> Result<Vec<Member>, sqlx::Error> {
        let rows: Vec<MemberRow> = sqlx::query_as(concat!(
            "SELECT ",
            member_columns!(),
            " FROM order_members WHERE task_id = ? ORDER BY slot"
        ))
        .bind(task)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Member::from).collect())
    }

    async fn seat_members(
        &self,
        task: i64,
        seats: &[NewMember],
    ) -> Result<Vec<Member>, sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        for s in seats {
            sqlx::query(
                "INSERT OR IGNORE INTO order_members(task_id, slot, kind, model, first_model, title, brief, files,
                                                     created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6, ?7, ?8, ?8)",
            )
            .bind(task)
            .bind(s.slot)
            .bind(s.kind.as_str())
            .bind(&s.model)
            .bind(&s.title)
            .bind(&s.brief)
            .bind(s.files.join("\n"))
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        self.members(task).await
    }

    async fn patch_member(
        &self,
        task: i64,
        slot: i64,
        p: MemberPatch,
    ) -> Result<Option<Member>, sqlx::Error> {
        update_member(&self.pool, task, slot, p).await
    }

    async fn escalate(
        &self,
        task: i64,
        slot: i64,
        from: &str,
        to: &str,
        why: &str,
    ) -> Result<(), sqlx::Error> {
        let now = now_ms();
        let line = format!("escalated from {from} → {to}: {why}");
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "UPDATE order_members SET model = ?3, updated_at = ?4 WHERE task_id = ?1 AND slot = ?2",
        )
        .bind(task)
        .bind(slot)
        .bind(to)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE work_orders SET note = CASE WHEN note = '' THEN ?2 ELSE note || '; ' || ?2 END WHERE task_id = ?1",
        )
        .bind(task)
        .bind(&line)
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO task_events(task_id, kind, note, created_at) VALUES (?, 'escalated', ?, ?)")
            .bind(task)
            .bind(&line)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    async fn reroute(
        &self,
        task: i64,
        seat: &NewMember,
        from: &str,
        why: &str,
    ) -> Result<(), sqlx::Error> {
        let now = now_ms();
        let line = format!("refused by {from}: moved to {}", seat.model);
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "INSERT INTO order_members(task_id, slot, kind, model, first_model, title, brief, files, rerouted_from,
                                       reroute_reason, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)
             ON CONFLICT(task_id, slot) DO UPDATE SET model = excluded.model, rerouted_from = excluded.rerouted_from,
                 reroute_reason = excluded.reroute_reason, updated_at = excluded.updated_at",
        )
        .bind(task)
        .bind(seat.slot)
        .bind(seat.kind.as_str())
        .bind(&seat.model)
        .bind(if from.trim().is_empty() { &seat.model } else { from })
        .bind(&seat.title)
        .bind(&seat.brief)
        .bind(seat.files.join("\n"))
        .bind(from)
        .bind(why)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE work_orders SET note = CASE WHEN note = '' THEN ?2 ELSE note || '; ' || ?2 END, refusal = ''
             WHERE task_id = ?1",
        )
        .bind(task)
        .bind(&line)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO task_events(task_id, kind, note, created_at) VALUES (?, 'rerouted', ?, ?)",
        )
        .bind(task)
        .bind(&line)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }

    async fn note_order(&self, task: i64, line: &str) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE work_orders SET note = CASE WHEN note = '' THEN ?2 ELSE note || '; ' || ?2 END
             WHERE task_id = ?1 AND instr(note, ?2) = 0",
        )
        .bind(task)
        .bind(line)
        .execute(&self.pool)
        .await
        .map(|_| ())
    }

    async fn settled_for(&self, task: i64) -> Result<Vec<Settled>, sqlx::Error> {
        let mut out = Vec::new();
        let ruling: Option<String> = sqlx::query_scalar(
            "SELECT ruling FROM work_orders WHERE task_id = ? AND trim(ruling) <> ''",
        )
        .bind(task)
        .fetch_optional(&self.pool)
        .await?;
        out.extend(ruling.map(|text| Settled {
            text,
            kind: SettledKind::Ruling,
        }));
        let head: Option<String> = sqlx::query_scalar(
            "SELECT h.settled FROM head_plans h JOIN work_orders w ON w.piece_id = h.piece_id AND w.batch = h.batch
             WHERE w.task_id = ?",
        )
        .bind(task)
        .fetch_optional(&self.pool)
        .await?;
        out.extend(
            head.unwrap_or_default()
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(|l| Settled {
                    text: l.to_owned(),
                    kind: SettledKind::Head,
                }),
        );
        let closed: Vec<(String, String)> = sqlx::query_as(
            "SELECT text, state FROM findings WHERE task_id = ? AND state IN ('fixed', 'deferred') ORDER BY id DESC",
        )
        .bind(task)
        .fetch_all(&self.pool)
        .await?;
        out.extend(closed.into_iter().map(|(text, state)| Settled {
            text,
            kind: if state == "fixed" {
                SettledKind::Fixed
            } else {
                SettledKind::Deferred
            },
        }));
        out.truncate(MAX_SETTLED_BLOCK);
        Ok(out)
    }

    async fn record_ruling(
        &self,
        task: &Task,
        r: &Ruling,
        reason: &str,
        manual: bool,
    ) -> Result<i64, sqlx::Error> {
        let now = now_ms();
        // Immediate: storing a decision may read before it writes.
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let id = insert_ruling(&mut tx, task, r, manual, now).await?;
        if !manual {
            sqlx::query(
                "UPDATE work_orders SET verdict = ?2, verdict_note = ?3 WHERE task_id = ?1",
            )
            .bind(task.id)
            .bind(r.verdict.as_str())
            .bind(reason.trim())
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(id)
    }

    async fn apply_owner_ruling(
        &self,
        decision: i64,
        verdict: Verdict,
        note: &str,
    ) -> Result<Option<Task>, sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let task: Option<Task> = sqlx::query_as(
            "UPDATE tasks SET state = 'todo', stage = 'queued', blocked_by_decision = NULL, paused_until = NULL,
               pause_reason = '', updated_at = ?2, state_changed_at = ?2
             WHERE state = 'blocked' AND blocked_by_decision = ?1
               AND id = (SELECT ruling_task FROM decisions WHERE id = ?1)
             RETURNING *",
        )
        .bind(decision)
        .bind(now)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(task) = task else {
            return Ok(None);
        };
        sqlx::query("UPDATE work_orders SET verdict = ?2, verdict_note = ?3 WHERE task_id = ?1")
            .bind(task.id)
            .bind(verdict.as_str())
            .bind(note.trim())
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO task_events(task_id, kind, note, created_at) VALUES (?, 'ruled', ?, ?)",
        )
        .bind(task.id)
        .bind(format!("the owner chose {}", verdict.as_str()))
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(task))
    }

    async fn ruling_task_of(&self, decision: i64) -> Result<Option<i64>, sqlx::Error> {
        sqlx::query_scalar("SELECT ruling_task FROM decisions WHERE id = ?")
            .bind(decision)
            .fetch_optional(&self.pool)
            .await
            .map(Option::flatten)
    }

    async fn park(
        &self,
        task: i64,
        patch: &str,
        shared: &BTreeMap<String, String>,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE work_orders SET parked_patch = ?2, parked_shared = ?3 WHERE task_id = ?1",
        )
        .bind(task)
        .bind(patch)
        .bind(json_map(shared))
        .execute(&self.pool)
        .await
        .map(|_| ())
    }

    async fn parked(&self, task: i64) -> Result<(String, BTreeMap<String, String>), sqlx::Error> {
        let row: Option<(String, String)> =
            sqlx::query_as("SELECT parked_patch, parked_shared FROM work_orders WHERE task_id = ?")
                .bind(task)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row
            .map(|(p, s)| (p, serde_json::from_str(&s).unwrap_or_default()))
            .unwrap_or_default())
    }

    async fn set_dropped_patch(&self, task: i64, patch: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE work_orders SET dropped_patch = ? WHERE task_id = ?")
            .bind(patch)
            .bind(task)
            .execute(&self.pool)
            .await
            .map(|_| ())
    }

    async fn set_phase(&self, task: i64, phase: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE work_orders SET phase = ? WHERE task_id = ?")
            .bind(phase)
            .bind(task)
            .execute(&self.pool)
            .await
            .map(|_| ())
    }

    async fn set_start_sha(&self, task: i64, sha: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE work_orders SET start_sha = ? WHERE task_id = ?")
            .bind(sha)
            .bind(task)
            .execute(&self.pool)
            .await
            .map(|_| ())
    }

    async fn add_faults(
        &self,
        task: i64,
        candidate: i64,
        examiner: i64,
        faults: &[NewFinding],
    ) -> Result<(), sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let fresh = sqlx::query(
            "INSERT OR IGNORE INTO member_exams(task_id, candidate, examiner, created_at) VALUES (?, ?, ?, ?)",
        )
        .bind(task)
        .bind(candidate)
        .bind(examiner)
        .bind(now)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            > 0;
        // A pair is examined once: its faults are never stored twice.
        if fresh {
            for f in faults {
                let proof = f
                    .proof
                    .as_ref()
                    .and_then(|p| serde_json::to_string(p).ok())
                    .unwrap_or_default();
                sqlx::query(
                    "INSERT INTO member_faults(task_id, candidate, examiner, severity, text, proof, proven, created_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(task)
                .bind(candidate)
                .bind(examiner)
                .bind(&f.severity)
                .bind(&f.text)
                .bind(proof)
                .bind(matches!(f.severity.as_str(), "blocking" | "major"))
                .bind(now)
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await
    }

    async fn exams_done(&self, task: i64) -> Result<Vec<(i64, i64)>, sqlx::Error> {
        sqlx::query_as(
            "SELECT candidate, examiner FROM member_exams WHERE task_id = ? ORDER BY candidate, examiner",
        )
        .bind(task)
        .fetch_all(&self.pool)
        .await
    }

    async fn faults_of(
        &self,
        task: i64,
        candidate: i64,
    ) -> Result<Vec<(String, String, bool)>, sqlx::Error> {
        sqlx::query_as(
            "SELECT severity, text, proven FROM member_faults WHERE task_id = ? AND candidate = ? ORDER BY id",
        )
        .bind(task)
        .bind(candidate)
        .fetch_all(&self.pool)
        .await
    }

    async fn member_cost(&self, task: i64, slot: i64) -> Result<f64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT coalesce(sum(cost_usd), 0.0) FROM runs WHERE task_id = ? AND member = ? AND role = 'starling'",
        )
        .bind(task)
        .bind(slot)
        .fetch_one(&self.pool)
        .await
    }

    async fn keep_attempt(&self, task: i64, keep: KeepAttempt<'_>) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "UPDATE work_orders SET kept_slot = ?2, phase = coalesce(?3, phase) WHERE task_id = ?1",
        )
        .bind(task)
        .bind(keep.slot)
        .bind(keep.phase)
        .execute(&mut *tx)
        .await?;
        for (slot, p) in keep.seats {
            update_member(&mut *tx, task, slot, p).await?;
        }
        tx.commit().await
    }

    async fn record_debate(
        &self,
        task: &Task,
        r: &Ruling,
        ruled: &DebateRuled<'_>,
        manual: bool,
    ) -> Result<i64, sqlx::Error> {
        // Immediate: storing a decision may read before it writes.
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "UPDATE work_orders SET ruling = ?2, dissent = ?3, kept_slot = ?4 WHERE task_id = ?1",
        )
        .bind(task.id)
        .bind(ruled.ruling.trim())
        .bind(ruled.dissent.trim())
        .bind(ruled.kept_slot)
        .execute(&mut *tx)
        .await?;
        let id = insert_ruling(&mut tx, task, r, manual, now_ms()).await?;
        tx.commit().await?;
        Ok(id)
    }

    async fn ask_refusal(
        &self,
        task: &Task,
        mut d: NewDecision,
        r: Refusal,
    ) -> Result<i64, sqlx::Error> {
        let now = now_ms();
        // Immediate: seats refused together are asked one after the other, and the second finds the first's question.
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let kept: Option<String> =
            sqlx::query_scalar("SELECT refusal FROM work_orders WHERE task_id = ?")
                .bind(task.id)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(asked) = Refusal::parse(&kept.unwrap_or_default()).filter(|a| !a.approved) {
            block_on(&mut tx, task.id, asked.decision, now).await?;
            tx.commit().await?;
            return Ok(asked.decision);
        }
        d.ruling_task = Some(task.id);
        let id = insert_decision(&mut tx, task.project_id, &d, now).await?;
        let draft = crate::drafts::DecisionDraft {
            task_id: task.id,
            text: String::new(),
            decision: d,
            ruling: false,
            refusal: true,
            ..Default::default()
        };
        hide_and_block(&mut tx, task.id, id, &draft, now).await?;
        let r = Refusal { decision: id, ..r };
        let line = format!("refused by {}: the owner chooses (decision {id})", r.model);
        sqlx::query(
            "UPDATE work_orders SET refusal = ?2,
               note = CASE WHEN note = '' THEN ?3 ELSE note || '; ' || ?3 END WHERE task_id = ?1",
        )
        .bind(task.id)
        .bind(r.json())
        .bind(&line)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO task_events(task_id, kind, note, created_at) VALUES (?, 'refusal_asked', ?, ?)",
        )
        .bind(task.id)
        .bind(&line)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    async fn refusal_of(&self, decision: i64) -> Result<Option<Refusal>, sqlx::Error> {
        let kept: Option<String> = sqlx::query_scalar(
            "SELECT w.refusal FROM work_orders w JOIN decisions d ON d.ruling_task = w.task_id WHERE d.id = ?",
        )
        .bind(decision)
        .fetch_optional(&self.pool)
        .await?;
        Ok(Refusal::parse(&kept.unwrap_or_default()).filter(|r| r.decision == decision))
    }

    async fn approve_refusal(&self, decision: i64) -> Result<Option<Task>, sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let task: Option<Task> = sqlx::query_as(
            "UPDATE tasks SET state = 'todo', stage = 'queued', blocked_by_decision = NULL, paused_until = NULL,
               pause_reason = '', updated_at = ?2, state_changed_at = ?2
             WHERE state = 'blocked' AND blocked_by_decision = ?1
               AND id = (SELECT ruling_task FROM decisions WHERE id = ?1)
             RETURNING *",
        )
        .bind(decision)
        .bind(now)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(task) = task else {
            return Ok(None);
        };
        sqlx::query(
            "UPDATE work_orders SET refusal = json_set(refusal, '$.approved', json('true'))
             WHERE task_id = ?1 AND refusal <> ''",
        )
        .bind(task.id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO task_events(task_id, kind, note, created_at) VALUES (?, 'refusal_agreed', ?, ?)",
        )
        .bind(task.id)
        .bind("the owner agreed to move the refused part")
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(task))
    }

    async fn clear_verdict(&self, task: i64) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE work_orders SET verdict = '', verdict_note = '' WHERE task_id = ?")
            .bind(task)
            .execute(&self.pool)
            .await
            .map(|_| ())
    }
}
