//! The sweep of the ended temporary specialties. When a piece is done or cancelled, Silbo decides for each
//! specialty made for it whether it stays as a kept one of the department or goes. The call and its reason are
//! recorded as a decision already decided, and the owner can still choose the other option.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use serde_json::json;

use super::silbo::{Asked, OrderUse, SpecialtyInput};
use super::{CustomSpecialty, State};
use crate::api::{AppState, Store};
use crate::db::now_ms;
use crate::departments::DepartmentView;
use crate::pipeline::{ask_silbo, silbo_seat};
use crate::work::{Decision, NewDecision, NewOption, SPECIALTY_ASKER};

/// How long a specialty whose call failed is left alone the first time, in milliseconds; it doubles with each
/// failure in a row, up to a day, so a call that keeps failing costs a few calls a day at most.
const RETRY_AFTER_MS: i64 = 10 * 60 * 1000;
const RETRY_MAX_MS: i64 = 24 * 60 * 60 * 1000;

/// The wait after the `failed`-th failure in a row.
fn retry_delay(failed: u32) -> i64 {
    RETRY_AFTER_MS
        .saturating_mul(1 << failed.saturating_sub(1).min(16))
        .min(RETRY_MAX_MS)
}

/// Start a sweep unless one is already running.
pub fn spawn_sweep<S: Store>(st: &AppState<S>) {
    if st.pipeline.is_closing() || !st.pipeline.begin_sweep() {
        return;
    }
    let st = st.clone();
    tokio::spawn(async move {
        sweep(&st).await;
        st.pipeline.end_sweep();
    });
}

/// Ask Silbo about every ended temporary specialty, one project after another. A project whose improvement
/// department is off keeps them temporary; a specialty whose call failed waits for a later pass.
pub async fn sweep<S: Store>(st: &AppState<S>) {
    let ended = match st.store.ended_temporary_specialties().await {
        Ok(all) => all,
        Err(e) => {
            crate::steps::note(format!("specialties: reading the ended ones failed: {e}"));
            return;
        }
    };
    let now = now_ms();
    st.pipeline
        .sweep_forget_except(&ended.iter().map(|c| c.id).collect::<HashSet<_>>());
    let mut by_project: BTreeMap<i64, Vec<CustomSpecialty>> = BTreeMap::new();
    for c in ended {
        if !st.pipeline.sweep_waits(c.id, now) {
            by_project.entry(c.project_id).or_default().push(c);
        }
    }
    for (project, all) in by_project {
        if st.pipeline.is_closing() {
            return;
        }
        sweep_project(st, project, all).await;
    }
}

async fn sweep_project<S: Store>(st: &AppState<S>, project: i64, all: Vec<CustomSpecialty>) {
    // Read once for the whole pass: the departments also say whether improvement works in the project.
    let departments = match st.store.departments(project, None).await {
        Ok(d) => d,
        Err(e) => {
            crate::steps::note(format!(
                "specialties: departments of {project} not read: {e}"
            ));
            return;
        }
    };
    if !departments
        .iter()
        .any(|d| d.key == "improvement" && d.active)
    {
        return;
    }
    let global = st.store.settings(None).await.unwrap_or_default();
    let local = st.store.settings(Some(project)).await.unwrap_or_default();
    let eff = crate::settings::effective(&global, &local);
    // A cap, an outage or a model not ready holds every call of the project: nothing else is read.
    let Some(seat) = silbo_seat(st, project, &eff).await else {
        return;
    };
    let p = match st.store.project(project).await {
        Ok(Some(p)) => p,
        Ok(None) => return,
        Err(e) => {
            crate::steps::note(format!("specialties: project {project} not read: {e}"));
            return;
        }
    };
    let cwd = p
        .folder
        .as_deref()
        .map(PathBuf::from)
        .filter(|f| f.is_dir())
        .unwrap_or_else(|| st.pipeline.worktrees.clone());
    let mut library: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut settled = false;
    for c in all {
        let piece = match st.store.task(c.task_id).await {
            Ok(Some(t)) if t.project_id == project => t,
            _ => continue,
        };
        // The department the specialty was made in, by the id its row keeps.
        let Some(department) = departments.iter().find(|d| d.id == c.department_id) else {
            crate::steps::note(format!(
                "specialties: department {} of specialty {} not found",
                c.department_id, c.id
            ));
            continue;
        };
        let key = &department.key;
        if !library.contains_key(key) {
            let songs = crate::songs::department_songs_or_none(&st.store, project, key).await;
            library.insert(key.clone(), songs);
        }
        let names = &library[key];
        let songs = c
            .songs
            .iter()
            .map(|r| {
                let name = names
                    .iter()
                    .find(|(s, _)| s == r)
                    .map_or(r.as_str(), |(_, n)| n);
                (r.clone(), name.to_owned())
            })
            .collect();
        let orders = match order_uses(st, &c).await {
            Ok(o) => o,
            Err(e) => {
                crate::steps::note(format!(
                    "specialties: orders of specialty {} not read: {e}",
                    c.id
                ));
                continue;
            }
        };
        let input = SpecialtyInput {
            project_name: p.name.clone(),
            department: department.name.clone(),
            peers: peers(department, &c),
            specialty: c.clone(),
            songs,
            piece: piece.clone(),
            orders,
            cwd: cwd.clone(),
            model: String::new(),
            effort: String::new(),
        };
        match ask_silbo(st, project, &eff, &seat, input).await {
            // A cap, an outage or a model not ready holds every other call of the project too.
            Asked::NoCall => break,
            Asked::Failed => st.pipeline.sweep_failed(c.id, now_ms(), retry_delay),
            Asked::Answer(out) => {
                let state = if out.keep {
                    State::Kept
                } else {
                    State::Dropped
                };
                let decision = specialty_decision(&c, department, &piece, out.keep, &out.reason);
                match st
                    .store
                    .settle_specialty(c.id, project, state, &out.reason, decision)
                    .await
                {
                    Ok(Some(_)) => settled = true,
                    Ok(None) => {}
                    Err(e) => {
                        crate::steps::note(format!(
                            "specialties: settling specialty {} failed: {e}",
                            c.id
                        ));
                        st.pipeline.sweep_failed(c.id, now_ms(), retry_delay);
                    }
                }
            }
        }
    }
    if settled {
        announce(st, project);
        crate::drafts::spawn_writer(st.clone(), project);
    }
}

fn announce<S: Store>(st: &AppState<S>, project: i64) {
    for kind in ["decisions", "projects", "departments"] {
        st.emit(kind, project, json!({}));
    }
}

/// The department's permanent and kept specialties but the one asked about, as `name (kind): description`.
fn peers(department: &DepartmentView, c: &CustomSpecialty) -> Vec<String> {
    department
        .specialties
        .iter()
        .filter(|s| s.state != State::Temporary.as_str() && s.key != c.key)
        .map(|s| format!("{} ({}): {}", s.name, s.kind, s.description))
        .collect()
}

/// The work orders that used the specialty, each with its findings.
async fn order_uses<S: Store>(
    st: &AppState<S>,
    c: &CustomSpecialty,
) -> Result<Vec<OrderUse>, sqlx::Error> {
    let mut uses = Vec::new();
    for o in st.store.specialty_orders(c.id).await? {
        let findings = st.store.findings_history(o.id).await?;
        uses.push(OrderUse {
            id: o.id,
            title: o.title,
            state: o.state,
            outcome: o.outcome,
            findings,
        });
    }
    Ok(uses)
}

/// The decision that records Silbo's call: already decided, with its pick first and recommended.
fn specialty_decision(
    c: &CustomSpecialty,
    department: &DepartmentView,
    piece: &crate::work::Task,
    keep: bool,
    reason: &str,
) -> NewDecision {
    let kept = NewOption {
        label: "Keep it".into(),
        summary: format!("«{}» stays with {}.", c.name, department.name),
        body: format!(
            "{} offers it to the next pieces of this project.",
            department.name
        ),
        pros: "Next pieces start with it; no need to make it again".into(),
        cons: "One more specialty for the head to weigh".into(),
        effect: "keep_specialty".into(),
        ..Default::default()
    };
    let dropped = NewOption {
        label: "Let it go".into(),
        summary: format!("«{}» goes; the record stays.", c.name),
        body: "It is not offered to later pieces.".into(),
        pros: "A shorter list for the head".into(),
        cons: "A later piece that needs it has to make it again".into(),
        effect: "drop_specialty".into(),
        ..Default::default()
    };
    let (mut options, pick) = if keep {
        (vec![kept, dropped], "keep_specialty")
    } else {
        (vec![dropped, kept], "drop_specialty")
    };
    for o in &mut options {
        o.recommended = o.effect == pick;
    }
    let piece_ref = format!("#{} «{}»", piece.id, piece.title);
    let what = if keep { "keeps" } else { "lets go of" };
    NewDecision {
        title: format!("Keep the specialty «{}» for {}?", c.name, department.name),
        summary: format!(
            "Silbo {what} the specialty «{}» made for piece {piece_ref}; you can change it.",
            c.name
        ),
        context: format!(
            "Silbo, the coach of continuous improvement, asks. Why it is asked: the piece {piece_ref} has ended and \
             the specialty «{}» ({}) was made only for it: {}. What keeping it brings: {} can assign it in the \
             project's next pieces. Silbo's reason: {reason}",
            c.name,
            c.kind.as_str(),
            c.description,
            department.name
        ),
        recommendation: reason.to_owned(),
        kind: "process".into(),
        asked_by: SPECIALTY_ASKER.into(),
        options,
        decided: Some(0),
        ..Default::default()
    }
}

/// The owner picked an option of a decision about a specialty: make its state follow, keeping Silbo's reason.
/// True when the decision is about specialties, so nobody else answers it.
pub async fn owner_chose<S: Store>(st: &AppState<S>, d: &Decision) -> bool {
    let all = match st.store.specialties_by_decision(d.id).await {
        Ok(all) => all,
        Err(e) => {
            crate::steps::note(format!(
                "specialties: reading those of decision {} failed: {e}",
                d.id
            ));
            return false;
        }
    };
    if all.is_empty() {
        return false;
    }
    let state = match d
        .options
        .iter()
        .find(|o| Some(o.id) == d.chosen)
        .map(|o| o.effect.as_str())
    {
        Some("keep_specialty") => State::Kept,
        Some("drop_specialty") => State::Dropped,
        _ => return true,
    };
    let mut changed = false;
    for c in all.iter() {
        match st
            .store
            .set_specialty_state(c.id, state, &c.reason, Some(d.id))
            .await
        {
            Ok(did) => changed |= did,
            Err(e) => crate::steps::note(format!(
                "specialties: moving specialty {} failed: {e}",
                c.id
            )),
        }
    }
    if changed {
        announce(st, d.project_id);
    }
    true
}
