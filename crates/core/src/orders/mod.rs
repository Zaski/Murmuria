//! Department heads and their work orders. Each piece Project direction files is one head's part of a request:
//! when the pipeline picks a piece up, the head of its department reads its assignment, its department board and its
//! own department's lessons, and writes work orders. The code checks every field ([`fit`]) and stores each order as
//! a task of its own (its parent is the piece) plus its order fields ([`store`]). Each order runs in a formation
//! (solo, parallel, chorus, debate or relay) of one to four starlings, and each starling reads only that order and
//! its own seat in it ([`prompt`]); when the last order is finished, the piece is done.
//!
//! A head organises; it never does the work. It runs read-only in the piece's worktree, on `head.model` and
//! `head.effort`.

pub mod fit;
pub mod prompt;
pub mod review;
pub mod store;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use serde_json::json;

pub use store::{HeadBoard, NewOrders, OrderStore, WorkOrderView};

use crate::api::{AppState, Store};
use crate::claude::Reply;
use crate::db::Project;
use crate::departments::DepartmentView;
use crate::pipeline::{
    self, Answer, Launch, Question, Stop, failure, halt, judge, patch, reroute, setting, stage,
};
use crate::settings::Effective;
use crate::work::{NewDecision, Task};

/// The department a piece with none, or an unknown one, belongs to: the old pipeline was all code work.
pub const DEFAULT_DEPARTMENT: &str = "engineering";

/// What a head answered.
#[derive(Debug, Clone, Default)]
pub struct HeadOut {
    pub answer: fit::HeadAnswer,
    pub reply: Reply,
}

/// What a starling of a report order answered.
#[derive(Debug, Clone, Default)]
pub struct ReportOut {
    pub summary: String,
    pub delivery: String,
    pub needs_user: String,
    pub question: Option<NewDecision>,
    /// Ideas and follow-ups for the backlog: (kind, title, details).
    pub backlog: Vec<(String, String, String)>,
    /// A relay leg's handoff to the next: what is done and what is left.
    pub handoff: String,
    pub reply: Reply,
}

/// The owner's language for an order's title: the request's, else the panel's when it is Spanish or English, else
/// English.
pub(crate) fn owner_language(request: Option<String>, eff: &[Effective]) -> String {
    if let Some(l) = request.filter(|l| !l.trim().is_empty()) {
        return l.trim().to_owned();
    }
    match setting(eff, "ui.language").as_str() {
        Some(l @ ("es" | "en")) => l.to_owned(),
        _ => "en".to_owned(),
    }
}

/// What tells one head answer from the next: its summary, its orders and its question.
fn head_gist(a: &fit::HeadAnswer) -> String {
    let mut gist = a.summary.trim().to_owned();
    for o in &a.orders {
        gist.push_str(&format!(
            "\n{} | {} | {}",
            o.title.trim(),
            o.what.trim(),
            o.model.trim()
        ));
    }
    gist.push_str(&format!("\n{}", a.needs_user.trim()));
    gist
}

/// One head call with retries of flagged runs, like any judged role.
async fn ask_head<S: Store>(
    st: &AppState<S>,
    project: i64,
    piece: i64,
    input: &mut prompt::HeadInput,
    round: &mut i64,
) -> Result<fit::HeadAnswer, Stop> {
    loop {
        let launch = Launch::new(project, piece, "head", &input.model, &input.effort);
        let out = st.pipeline.worker.head(input.clone()).await;
        let (answer, found) = match out {
            Ok(o) => {
                let answer = Answer {
                    summary: &o.answer.summary,
                    gist: head_gist(&o.answer),
                    diff: None,
                    asked: !o.answer.needs_user.trim().is_empty(),
                };
                let found = judge(st, &launch, &o.reply, answer).await;
                (o.answer, found)
            }
            Err(e) => {
                // A head has no head to rule on it: out of rounds, its piece blocks.
                let note = failure(st, &launch, Some(&mut *round), pipeline::MAX_ROUNDS, e)
                    .await
                    .map_err(Stop::uncapped)?;
                input.retry = Some(note);
                continue;
            }
        };
        if let Some(stop) = halt(st, project, piece).await {
            return Err(stop);
        }
        let next = reroute(st, &launch, round, pipeline::MAX_ROUNDS, &found)
            .await
            .map_err(Stop::uncapped)?;
        match next {
            Some(note) => input.retry = Some(note),
            None => return Ok(answer),
        }
    }
}

/// The piece's department as the project has it: its own, or engineering when it has none or an unknown one.
fn department_of<'a>(all: &'a [DepartmentView], key: &str) -> Option<&'a DepartmentView> {
    all.iter()
        .find(|d| d.key == key)
        .or_else(|| all.iter().find(|d| d.key == DEFAULT_DEPARTMENT))
}

/// The head stage of a piece: its head writes the work orders and the piece waits for them. It always ends in a
/// stop: [`Stop::Ordered`] when the orders are stored, or why they are not.
pub(crate) async fn order_piece<S: Store>(
    st: &AppState<S>,
    p: &Project,
    piece: Task,
    eff: &[Effective],
    cwd: PathBuf,
) -> Stop {
    match head_stage(st, p, piece, eff, cwd).await {
        Ok(()) => Stop::Ordered,
        Err(stop) => stop,
    }
}

async fn head_stage<S: Store>(
    st: &AppState<S>,
    p: &Project,
    piece: Task,
    eff: &[Effective],
    cwd: PathBuf,
) -> Result<(), Stop> {
    let all = st.store.departments(p.id, None).await.unwrap_or_default();
    let Some(dept) = department_of(&all, &piece.department).cloned() else {
        return Err(Stop::Blocked(format!(
            "The project has no {DEFAULT_DEPARTMENT} department to write this piece's work orders"
        )));
    };
    patch(st, piece.id, stage("ordering")).await;
    let text = |k: &str, d: &str| setting(eff, k).as_str().unwrap_or(d).to_owned();
    let starling_model = text("starling.model", "sonnet");
    let starling_effort = text("starling.effort", "auto");
    let models = fit::offered_for(eff);
    let songs = fit::songs_of(&all);
    let specialties = fit::starling_specialties(&dept);
    let language = st.store.piece_language(piece.id).await.ok().flatten();
    let board = st
        .store
        .head_board(piece.id, &dept.key)
        .await
        .unwrap_or_default();
    let findings: Vec<String> = st
        .store
        .open_findings(piece.id)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|f| f.text)
        .collect();
    let manual = setting(eff, "project.mode").as_str() == Some("manual");
    let mut input = prompt::HeadInput {
        piece: piece.clone(),
        you_are: crate::departments::prompt_line(&dept),
        owner_language: owner_language(language, eff),
        board,
        lessons: pipeline::active_lessons(st, p.id, &dept.key).await,
        rules: crate::work::owner_rules(&st.store, p.id).await,
        preferences: crate::api::preferences(eff),
        specialties: specialties
            .iter()
            .map(|s| format!("{}: {}", s.key, s.name))
            .collect(),
        songs: songs
            .iter()
            .map(|s| format!("{}: {}", s.reference, s.name))
            .collect(),
        models: models.iter().map(fit::Offered::line).collect(),
        starling_default: format!("{starling_model}, {starling_effort} effort"),
        specialty_keys: specialties.iter().map(|s| s.key.clone()).collect(),
        song_refs: songs.iter().map(|s| s.reference.clone()).collect(),
        model_refs: models.iter().map(|m| m.model_ref.clone()).collect(),
        manual,
        may_choose: setting(eff, "tools.heads_may_choose")
            .as_bool()
            .unwrap_or(false),
        findings,
        unusable: Vec::new(),
        retry: None,
        cwd,
        model: text("head.model", "opus"),
        effort: crate::settings::effort_flag(&setting(eff, "head.effort")),
    };
    let ctx = fit::FitContext {
        department: &dept,
        songs: &songs,
        models: &models,
        fallback_model: &starling_model,
        fallback_effort: &starling_effort,
        piece_size: &piece.size,
    };
    let mut round = piece.review_round;
    let mut answer = ask_head(st, p.id, piece.id, &mut input, &mut round).await?;
    let call = fit::head_call(&answer.settled, &answer.needs_user, manual);
    if !call.ask.is_empty() {
        let mut q = Question::new(&call.ask, answer.question.take());
        if !call.confirm.is_empty() && !q.ask.context.trim().is_empty() {
            q.ask.context = format!(
                "{}\n\nAlso yours to confirm (manual mode):\n{}",
                q.ask.context.trim(),
                fit::confirm_list(&call.confirm)
            );
        }
        return Err(Stop::Waiting("head", Box::new(q)));
    }
    let mut settled = call.settled;
    let orders = match fit::fit(&answer, &ctx) {
        Ok(orders) => orders,
        Err(why) => {
            crate::steps::note(format!(
                "task {}: the head's work orders cannot be used: {}",
                piece.id,
                why.join("; ")
            ));
            input.unusable = why;
            input.retry = None;
            let again = ask_head(st, p.id, piece.id, &mut input, &mut round).await?;
            let call = fit::head_call(&again.settled, &again.needs_user, manual);
            match fit::fit(&again, &ctx) {
                Ok(orders) if call.ask.is_empty() => {
                    settled = call.settled;
                    answer = again;
                    orders
                }
                _ => {
                    crate::steps::note(format!(
                        "task {}: the head gave no usable work order twice: one for the whole piece",
                        piece.id
                    ));
                    vec![fit::fallback_order(&piece, &ctx)]
                }
            }
        }
    };
    let summary = fit::summary(&answer.summary);
    let plan = fit::render_plan(piece.id, &summary, &settled, &orders);
    let saved = st
        .store
        .save_orders(NewOrders {
            piece_id: piece.id,
            department: &dept.key,
            summary: &summary,
            settled: &settled,
            plan_text: &plan,
            orders: &orders,
        })
        .await;
    match saved {
        Ok(Some(ids)) => {
            crate::steps::note(format!(
                "task {}: {} wrote {} work order{} ({})",
                piece.id,
                dept.head,
                ids.len(),
                if ids.len() == 1 { "" } else { "s" },
                ids.iter()
                    .map(i64::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            for kind in ["tasks", "projects"] {
                st.emit(kind, p.id, json!({}));
            }
            Ok(())
        }
        Ok(None) => Err(Stop::Withdrawn),
        Err(e) => Err(Stop::Blocked(format!(
            "The work orders could not be stored: {e}"
        ))),
    }
}

/// After an order ends (done, cancelled or deleted): when it was the last open one of its piece, the piece goes back
/// to the queue to be integrated, or, with nothing to integrate, it is done (or cancelled), posts its one notice and
/// its request's plan hears of it.
pub(crate) async fn after_order<S: Store>(st: &AppState<S>, piece_id: i64) {
    let touches = crate::integrate::to_integrate(st, piece_id).await;
    let finished = match st.store.finish_piece(piece_id, touches.as_deref()).await {
        Ok(f) => f,
        Err(e) => {
            crate::steps::note(format!("task {piece_id}: cannot finish the piece: {e}"));
            return;
        }
    };
    let Some((piece, branch)) = finished else {
        return;
    };
    crate::steps::note(format!(
        "task {piece_id}: {} / {}",
        piece.state, piece.stage
    ));
    st.emit("tasks", piece.project_id, json!({"task": piece}));
    st.emit("projects", piece.project_id, json!({}));
    if piece.state == "todo" {
        // What its orders did, for the notice of its integration: a stopped integration replaces the outcome.
        let _ = st
            .store
            .add_task_event(piece.id, "committed", &piece.outcome)
            .await;
        st.pipeline.kick();
        return;
    }
    if piece.state == "cancelled" && !crate::integrate::busy(st, piece.id).await {
        crate::integrate::leftovers(st, piece.id).await;
    }
    if piece.state == "done" {
        pipeline::task_notice(
            st,
            piece.project_id,
            piece.id,
            format!(
                "task_done|{}|{}|{branch}",
                piece.id,
                pipeline::notice_part(&piece.title)
            ),
            &piece.outcome,
        )
        .await;
    }
    crate::direction::after_task(st, piece.id).await;
}
