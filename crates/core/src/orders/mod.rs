//! Department heads and their work orders. Each piece Project direction files is one head's part of a request:
//! when the pipeline picks a piece up, the head of its department reads its assignment, its department board and its
//! own department's lessons, and writes work orders. The code checks every field ([`fit`]) and stores each order as
//! a task of its own (its parent is the piece) plus its order fields ([`store`]). Each order runs in a formation
//! (solo, parallel, chorus, debate or relay) of one to four starlings, and each starling reads only that order and
//! its own seat in it ([`prompt`]); when the last order is finished, the piece is done.
//!
//! A head organises; it never does the work. It runs read-only in the piece's worktree, on `head.model` and
//! `head.effort`.

pub mod dossier;
pub mod fit;
pub mod prompt;
pub mod review;
pub mod store;
#[cfg(test)]
mod tests;
pub mod warning;

use std::path::PathBuf;

use serde_json::json;

pub use dossier::DossierRow;
pub use store::OVERSPENT;
pub use store::{
    AskTrail, AuditRun, Cascaded, EarlierOrder, HeadBoard, NewAsks, NewOrders, OrderStore,
    WorkOrderView,
};

use crate::api::{AppState, Store};
use crate::claude::Reply;
use crate::db::Project;
use crate::departments::DepartmentView;
use crate::pipeline::{
    self, Answer, Launch, Question, Stop, TaskPatch, failure, halt_off_cap, halt_on, judge, patch,
    reroute, setting, stage,
};
use crate::settings::Effective;
use crate::work::{NewBacklog, NewDecision, Task};

/// The department a piece with none, or an unknown one, belongs to: the old pipeline was all code work.
pub const DEFAULT_DEPARTMENT: &str = "engineering";

/// SQL for the department a run worked for, the one rule every query of runs keeps: its task's own, else the
/// department of the piece its order belongs to, else the parameter `$fallback` (bind [`DEFAULT_DEPARTMENT`]). A run
/// without a task (the lead's or the direction's call) has none, the empty key. `t` is the run's task and `p` the
/// piece of its order, both joined with LEFT JOIN.
macro_rules! run_department {
    ($fallback:literal) => {
        concat!(
            "(CASE WHEN t.id IS NULL THEN '' ELSE coalesce(nullif(t.department, ''), nullif(p.department, ''), ",
            $fallback,
            ") END)"
        )
    };
}
pub(crate) use run_department;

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
    for s in &a.new_specialties {
        gist.push_str(&format!(
            "\nnew {} {} | {}",
            s.kind.trim(),
            s.name.trim(),
            s.what.trim()
        ));
    }
    for ask in &a.asks {
        gist.push_str(&format!(
            "\nask {} | {} | {}",
            ask.to.trim(),
            ask.title.trim(),
            ask.what.trim()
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
    let call = crate::outage::gather::Call {
        project,
        role: "head",
        model: &input.model,
        tools: true,
    };
    let seat = crate::outage::gather::seat(st, call)
        .await
        .map_err(Stop::Cap)?;
    let mut again = !input.unusable.is_empty();
    loop {
        // One more call only while the work may go on; the first one starts right after the claim.
        if again && let Some(stop) = halt_on(st, project, piece, &seat.model).await {
            return Err(stop);
        }
        again = true;
        let launch = Launch::seated(project, piece, "head", &seat, &input.effort);
        let call = prompt::HeadInput {
            model: launch.model.clone(),
            effort: launch.effort.clone(),
            ..input.clone()
        };
        let out = st.pipeline.worker.head(call).await;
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
        // An answer that came is kept with the project stopped or at its cap: its orders wait like any other work.
        if let Some(Stop::Withdrawn) = halt_off_cap(st, project, piece).await {
            return Err(Stop::Withdrawn);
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

/// What a work order's starlings carry: its own songs, then the custom specialties it was written with and their
/// songs (see [`prompt::carried`]). What cannot be read is noted and left out.
pub async fn carried_by<S: Store>(store: &S, project: i64, task: i64) -> prompt::Carried {
    use crate::songs::At;
    let read = |what: &str, e: sqlx::Error| {
        crate::steps::note(format!("task {task}: {what} not read: {e}"));
    };
    let refs = match store.order_song_refs(task).await {
        Ok(found) => found.map(|(_, refs)| refs).unwrap_or_default(),
        Err(e) => {
            read("its songs", e);
            Vec::new()
        }
    };
    let made = store.order_specialties(task).await.unwrap_or_else(|e| {
        read("its custom specialties", e);
        Default::default()
    });
    if refs.is_empty() && made.specialty.is_none() && made.songs.is_empty() {
        return prompt::Carried::default();
    }
    // One read of the library at the order's layer serves its own songs and its specialties' songs.
    let library = store
        .songs(At::Order(project, task))
        .await
        .unwrap_or_else(|e| {
            read("its song library", e);
            Vec::new()
        });
    prompt::carried(crate::songs::order_songs(&refs, &library), &made, &library)
}

/// The piece whose head may ask other departments, and what keeping and storing its asks needs.
struct Asking<'a> {
    piece: &'a Task,
    department: &'a DepartmentView,
    manual: bool,
    /// The rounds of asks the piece made already.
    rounds: i64,
}

/// The asks of an answer that may be stored, with a note for each one dropped: all of them once the piece asked its
/// [`fit::MAX_ASK_ROUNDS`] rounds, else what [`fit::fit_asks`] keeps.
fn kept_asks(
    a: &fit::HeadAnswer,
    ctx: &fit::FitContext,
    rounds: i64,
) -> (Vec<fit::Ask>, Vec<String>) {
    if a.asks.is_empty() {
        return (Vec::new(), Vec::new());
    }
    if rounds >= fit::MAX_ASK_ROUNDS {
        return (
            Vec::new(),
            vec![format!(
                "this piece already asked {rounds} times: every ask dropped"
            )],
        );
    }
    fit::fit_asks(a, ctx)
}

/// Keep and store the asks of an answer. Err with how the head stage ends when some are kept (the piece waits for
/// them, or why it cannot); Ok with a note for each ask dropped when none is, and the answer's orders go on. Orders
/// that come with asks are dropped: the head writes them once the deliveries are in.
async fn take_asks<S: Store>(
    st: &AppState<S>,
    asking: &Asking<'_>,
    ctx: &fit::FitContext<'_>,
    answer: &fit::HeadAnswer,
    settled: &[String],
) -> Result<Vec<String>, Stop> {
    let piece = asking.piece.id;
    let (asks, notes) = kept_asks(answer, ctx, asking.rounds);
    for note in &notes {
        crate::steps::note(format!("task {piece}: {note}"));
    }
    if asks.is_empty() {
        return Ok(notes);
    }
    if !answer.orders.is_empty() {
        crate::steps::note(format!(
            "task {piece}: the head asked other departments: its {} work order{} dropped until they deliver",
            answer.orders.len(),
            if answer.orders.len() == 1 { "" } else { "s" }
        ));
    }
    let summary = fit::summary(&answer.summary);
    let saved = st
        .store
        .save_asks(
            NewAsks {
                piece_id: piece,
                department: &asking.department.key,
                summary: &summary,
                settled,
                asks: &asks,
                manual: asking.manual,
            },
            crate::db::now_ms(),
        )
        .await;
    Err(match saved {
        Ok(Some(ids)) => {
            let asked: Vec<String> = asks
                .iter()
                .zip(&ids)
                .map(|(a, id)| format!("{} (task {id})", a.to))
                .collect();
            crate::steps::note(format!(
                "task {piece}: {} asked {}",
                asking.department.head,
                asked.join(", ")
            ));
            Stop::Asked
        }
        Ok(None) => Stop::Withdrawn,
        Err(e) => Stop::Blocked(format!("The asks could not be stored: {e}")),
    })
}

/// The ref that keeps the change of a dropped order, on top of what its piece had then.
pub(crate) fn dropped_ref(order: i64) -> String {
    format!("refs/murmuria/dropped/{order}")
}

/// What the head of a piece planned again reads of its earlier orders: nothing unless its last batch had a dropped one
/// or was stopped for what the piece had cost.
async fn earlier<S: Store>(
    st: &AppState<S>,
    piece: i64,
    cwd: &std::path::Path,
) -> (prompt::Earlier, Vec<EarlierOrder>) {
    let orders = match st.store.orders_so_far(piece).await {
        Ok(orders) => orders,
        Err(e) => {
            crate::steps::note(format!("task {piece}: its earlier orders not read: {e}"));
            Vec::new()
        }
    };
    let last = orders.last().map_or(0, |o| o.batch);
    let dropped: Vec<EarlierOrder> = orders
        .iter()
        .filter(|o| o.batch == last && o.dropped())
        .cloned()
        .collect();
    let mut read = prompt::Earlier::default();
    if dropped.is_empty() {
        if !orders.iter().any(|o| o.batch == last && o.taken_back()) {
            return (read, dropped);
        }
        let events = st.store.task_events(piece).await.unwrap_or_default();
        read.overspent = events
            .into_iter()
            .rfind(|e| e.kind == store::OVERSPENT)
            .map(|e| e.note)
            .unwrap_or_default();
    }
    for o in &dropped {
        let kept = dropped_ref(o.task_id);
        let kept = crate::formation::git::has_ref(cwd, &kept)
            .await
            .then_some(kept);
        read.dropped.push(prompt::dropped_line(o, kept.as_deref()));
    }
    for o in &orders {
        if o.done() {
            read.done.push(prompt::done_line(o));
        } else if o.batch == last && o.taken_back() {
            read.waiting.push(prompt::waiting_line(o));
        }
    }
    (read, dropped)
}

/// A dropped order: its piece goes back to its head, who plans what is missing before any order that counted on it
/// runs. False when the piece goes on without it (see [`OrderStore::replan_piece`]).
pub(crate) async fn replan<S: Store>(st: &AppState<S>, dropped: &Task, why: &str) -> bool {
    match st.store.replan_piece(dropped.id, why).await {
        Ok(Some(piece)) => {
            crate::steps::note(format!(
                "task {}: goes back to its head, order {} was dropped",
                piece.id, dropped.id
            ));
            st.emit("tasks", piece.project_id, json!({"task": piece}));
            st.emit("projects", piece.project_id, json!({}));
            true
        }
        Ok(None) => false,
        Err(e) => {
            crate::steps::note(format!(
                "task {}: its piece not planned again: {e}",
                dropped.id
            ));
            false
        }
    }
}

/// The work of a dropped order that nobody will plan again goes to the backlog, so what the piece lacks is written
/// down. Not when the owner chose to leave it out: a part a model refused, or a debate.
pub(crate) async fn missing_to_backlog<S: Store>(st: &AppState<S>, dropped: i64, why: &str) {
    let (Ok(Some(task)), Ok(Some(order))) = (
        st.store.task(dropped).await,
        st.store.work_order(dropped).await,
    ) else {
        return;
    };
    if !order.refusal.is_empty() || order.phase == "arbitrating" {
        return;
    }
    let entry = NewBacklog {
        kind: "improvement".into(),
        title: fit::clip(&task.title, 120),
        details: format!(
            "{} was dropped and its piece (task {}) was integrated without it.\nWhy: {}\n\n{}\n\nDone when: {}",
            order.code,
            order.piece_id,
            why.trim(),
            task.objective.trim(),
            task.done_when.trim()
        ),
        trigger_note: String::new(),
        department: task.department.clone(),
    };
    match st
        .store
        .add_backlog(task.project_id, entry, "head", "proposed")
        .await
    {
        Ok(_) => st.emit("backlog", task.project_id, json!({})),
        Err(e) => crate::steps::note(format!("task {dropped}: not in the backlog: {e}")),
    }
}

/// The head of a piece planned again wrote no more orders: the piece ends with what is done.
async fn go_on_without<S: Store>(st: &AppState<S>, piece: i64, why: &str) {
    let _ = st.store.add_task_event(piece, "left_out", why).await;
    patch(
        st,
        piece,
        TaskPatch {
            state: Some("todo".into()),
            stage: Some("ordered".into()),
            ..Default::default()
        },
    )
    .await;
    after_order(st, piece).await;
}

/// The head stage of a piece: its head writes the work orders, or asks other departments first, and the piece waits
/// for them. It always ends in a stop: [`Stop::Ordered`] when the orders are stored, [`Stop::Asked`] when the asks
/// are, or why neither is.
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
    let vetoes = crate::vigia::vetoes(&setting(eff, "vigia.vetoes"));
    let songs = crate::songs::head_songs_or_none(&st.store, p.id).await;
    let specialties = crate::departments::assignable(&dept);
    let request = st
        .store
        .piece_request(piece.id)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    // A request Rumbo refused to coordinate is directed by the unrestricted model that took it over: so are its orders.
    let fallback = request.fallback_model;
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
    let context_warnings = warning::head_lines(st, p.id, &dept.key).await;
    let (earlier, dropped) = earlier(st, piece.id, &cwd).await;
    let replanning = !dropped.is_empty() || !earlier.overspent.is_empty();
    let manual = setting(eff, "project.mode").as_str() == Some("manual");
    let phase = crate::phase::Phase::of(eff, &piece);
    let trail = st.store.ask_trail(piece.id).await.unwrap_or_default();
    // A head deep in a chain of asks, or that asked its rounds already, is offered no department to ask; nor ever
    // one up its chain, nor a coordinating one (service, direction), which writes no work orders.
    let ask_keys: Vec<String> =
        if trail.chain.len() < fit::MAX_ASK_DEPTH && trail.rounds < fit::MAX_ASK_ROUNDS {
            all.iter()
                .filter(|d| {
                    d.active
                        && d.key != dept.key
                        && d.area != "coordinate"
                        && !trail.chain.contains(&d.key)
                })
                .map(|d| d.key.clone())
                .collect()
        } else {
            Vec::new()
        };
    let mut input = prompt::HeadInput {
        piece: piece.clone(),
        you_are: crate::departments::prompt_line(&dept, &songs),
        owner_language: owner_language(request.language, eff),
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
        kept_songs: crate::departments::kept_songs(&dept)
            .iter()
            .map(|s| format!("{}: {}", s.name, s.description))
            .collect(),
        models: models.iter().map(fit::Offered::line).collect(),
        starling_default: format!("{starling_model}, {starling_effort} effort"),
        specialty_keys: specialties.iter().map(|s| s.key.clone()).collect(),
        song_refs: songs.iter().map(|s| s.reference.clone()).collect(),
        model_refs: models.iter().map(|m| m.model_ref.clone()).collect(),
        ask_keys: ask_keys.clone(),
        manual,
        phase,
        may_choose: setting(eff, "tools.heads_may_choose")
            .as_bool()
            .unwrap_or(false),
        veto: crate::vigia::work_vetoes(&vetoes)
            .into_iter()
            .map(|v| match v.note.trim() {
                "" => v.value.clone(),
                note => format!("{} (owner's note: {note})", v.value),
            })
            .collect(),
        findings,
        earlier,
        unusable: Vec::new(),
        context_warnings,
        retry: None,
        cwd,
        effort: {
            let effort = crate::settings::effort_flag(&setting(eff, "head.effort"));
            match &fallback {
                Some(m) => crate::providers::effort_for(m, &effort),
                None => effort,
            }
        },
        model: fallback.unwrap_or_else(|| text("head.model", "opus")),
    };
    let ctx = fit::FitContext {
        department: &dept,
        songs: &songs,
        models: &models,
        vetoes: &vetoes,
        fallback_model: &starling_model,
        fallback_effort: &starling_effort,
        phase,
        piece_size: &piece.size,
        askable: &ask_keys,
        ask_chain: &trail.chain,
    };
    let asking = Asking {
        piece: &piece,
        department: &dept,
        manual,
        rounds: trail.rounds,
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
    let ask_notes = take_asks(st, &asking, &ctx, &answer, &call.settled).await?;
    let mut settled = call.settled;
    if replanning && answer.orders.is_empty() {
        crate::steps::note(format!(
            "task {}: {} needs no more orders",
            piece.id, dept.head
        ));
        go_on_without(st, piece.id, &fit::summary(&answer.summary)).await;
        return Ok(());
    }
    let fitted = match fit::fit(&answer, &ctx) {
        Ok(fitted) => fitted,
        Err(mut why) => {
            crate::steps::note(format!(
                "task {}: the head's work orders cannot be used: {}",
                piece.id,
                why.join("; ")
            ));
            // The head hears why its asks went too, when they did.
            why.extend(ask_notes);
            input.unusable = why;
            input.retry = None;
            let again = ask_head(st, p.id, piece.id, &mut input, &mut round).await?;
            let call = fit::head_call(&again.settled, &again.needs_user, manual);
            if call.ask.is_empty() {
                take_asks(st, &asking, &ctx, &again, &call.settled).await?;
            }
            match fit::fit(&again, &ctx) {
                Ok(fitted) if call.ask.is_empty() => {
                    settled = call.settled;
                    answer = again;
                    fitted
                }
                _ if replanning => {
                    // One order for the whole piece would do again what is done: it ends with what it has.
                    let why = "the head gave no usable work order twice";
                    crate::steps::note(format!("task {}: {why}", piece.id));
                    for o in &dropped {
                        missing_to_backlog(st, o.task_id, &o.outcome).await;
                    }
                    go_on_without(st, piece.id, why).await;
                    return Ok(());
                }
                // The order for the whole piece uses none of the head's new specialties: none is made.
                _ => {
                    crate::steps::note(format!(
                        "task {}: the head gave no usable work order twice: one for the whole piece",
                        piece.id
                    ));
                    fit::Fitted {
                        orders: vec![fit::fallback_order(&piece, &ctx)],
                        ..Default::default()
                    }
                }
            }
        }
    };
    for note in &fitted.specialty_notes {
        crate::steps::note(format!("task {}: {note}", piece.id));
    }
    let summary = fit::summary(&answer.summary);
    // Their codes go on from the ones the piece already had.
    let before = st.store.last_position(piece.id).await.unwrap_or(0);
    let plan = fit::render_plan(piece.id, before, &summary, &settled, &fitted);
    let saved = st
        .store
        .save_orders(NewOrders {
            piece_id: piece.id,
            department: &dept.key,
            summary: &summary,
            settled: &settled,
            plan_text: &plan,
            orders: &fitted.orders,
            specialties: &fitted.specialties,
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
            // New specialties show in the Team view at once.
            if !fitted.specialties.is_empty() {
                st.emit("departments", p.id, json!({}));
            }
            Ok(())
        }
        Ok(None) => Err(Stop::Withdrawn),
        Err(e) => Err(Stop::Blocked(format!(
            "The work orders could not be stored: {e}"
        ))),
    }
}

/// Past this many times what a piece of its size costs, it stops and its head plans the rest again.
const OVERSPENT_TIMES: f64 = 2.0;

/// Stop a piece that has cost far more than expected with orders still to do: its head plans the least that finishes
/// it. Once per piece, so a piece that is simply large goes on after its head has looked again.
async fn rein_in<S: Store>(st: &AppState<S>, piece_id: i64) -> bool {
    let Ok(Some(piece)) = st.store.task(piece_id).await else {
        return false;
    };
    let samples = st
        .store
        .size_costs(piece.project_id)
        .await
        .unwrap_or_default();
    let forecast = crate::direction::plan::median_costs(&samples)
        .of(&piece.size)
        .usd;
    match st
        .store
        .stop_overspent(piece_id, forecast, OVERSPENT_TIMES)
        .await
    {
        Ok(Some(piece)) => {
            crate::steps::note(format!(
                "task {piece_id}: past {OVERSPENT_TIMES} times its forecast, goes back to its head"
            ));
            st.emit("tasks", piece.project_id, json!({"task": piece}));
            st.emit("projects", piece.project_id, json!({}));
            st.pipeline.kick();
            true
        }
        Ok(None) => false,
        Err(e) => {
            crate::steps::note(format!("task {piece_id}: its cost not checked: {e}"));
            false
        }
    }
}

/// After an order ends (done, cancelled or deleted): when it was the last open one of its piece, the piece goes back
/// to the queue to be integrated, or, with nothing to integrate, it is done (or cancelled), posts its one notice and
/// its request's plan hears of it.
pub(crate) async fn after_order<S: Store>(st: &AppState<S>, piece_id: i64) {
    if rein_in(st, piece_id).await {
        return;
    }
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
    if piece.state == "done" {
        // Its deliveries were posted as it ended, and the pieces that waited for it may go on.
        st.emit("board", piece.project_id, json!({}));
        st.pipeline.kick();
    }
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
        crate::writer::tell_finished(st, &piece, |title| {
            format!("task_done|{}|{title}|{branch}", piece.id)
        })
        .await;
    }
    crate::direction::after_task(st, piece.id).await;
}
