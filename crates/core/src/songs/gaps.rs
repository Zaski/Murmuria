//! Gaps in the songs library: know-how a department's starlings lacked that no song of theirs gave. The coach
//! reports them; a gap seen in [`SONG_GAP_REPEATS`] work orders becomes a decision that proposes its song, and the
//! owner's choice adds it to the project, to every project, or leaves it out. The database side is in
//! [`super::store`].

use serde::Deserialize;
use serde_json::json;

use super::SongStore;
use super::store::CoachGaps;
use crate::api::{AppState, Store};
use crate::db::now_ms;
use crate::work::{Decision, NewDecision, NewOption, SONG_ASKER, SONG_EFFECTS};

/// In how many work orders the same gap shows up before its song is proposed.
pub const SONG_GAP_REPEATS: i64 = 2;
/// Longest gap title, in characters.
pub const GAP_TITLE_MAX: usize = 200;
/// At most how many open and proposed gaps the coach is shown.
pub const GAPS_IN_PROMPT: i64 = 12;
/// At most how many declined gaps the coach is shown.
pub const DECLINED_IN_PROMPT: i64 = 8;

/// What the coach says about a gap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GapKind {
    /// The order lacked nothing a song would have given.
    #[default]
    None,
    /// A gap that is none of the open ones.
    New,
    /// The same gap as an open one.
    Repeat,
}

/// A gap as the coach reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct GapReport {
    pub kind: GapKind,
    /// The open gap it repeats, when the kind is repeat; 0 otherwise.
    #[serde(default)]
    pub repeat_of: i64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub song_name: String,
    /// The whole song that fills the gap.
    #[serde(default)]
    pub song_text: String,
}

/// A recorded gap.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Gap {
    pub id: i64,
    pub project_id: i64,
    /// The department's key.
    pub department: String,
    pub title: String,
    /// The proposed song's name and text.
    pub name: String,
    pub body: String,
    /// In how many work orders it showed up.
    pub seen: i64,
    /// Those work orders' task ids, space-separated.
    pub tasks: String,
    /// open, proposed (a decision asks about it), adopted (its song is in the library) or declined.
    pub state: String,
    pub decision_id: Option<i64>,
    pub song_id: Option<i64>,
}

impl Gap {
    /// The task ids of the work orders it showed up in.
    pub fn task_ids(&self) -> Vec<i64> {
        self.tasks
            .split_whitespace()
            .filter_map(|t| t.parse().ok())
            .collect()
    }
}

/// What recording a gap did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recorded {
    pub gap: i64,
    /// The decision it opened, when it reached [`SONG_GAP_REPEATS`] orders now.
    pub decision: Option<i64>,
}

/// The question the owner is asked about a gap's song, as the coach drafts it (the lead writes it for the owner).
/// `department` is the department's name and `orders` the work orders the gap showed up in: (task id, title). The
/// options' order is the order of `SONG_EFFECTS`.
pub fn gap_decision(gap: &Gap, department: &str, orders: &[(i64, String)]) -> NewDecision {
    let option =
        |label: &str, summary: String, body: String, pros: &str, cons: &str, i: usize| NewOption {
            label: label.into(),
            summary,
            body,
            pros: pros.into(),
            cons: cons.into(),
            recommended: i == 0,
            effect: SONG_EFFECTS[i].into(),
            ..Default::default()
        };
    let seen_in: Vec<String> = orders
        .iter()
        .map(|(id, title)| format!("#{id} «{title}»"))
        .collect();
    NewDecision {
        title: format!("Where to add the song «{}»", gap.name),
        summary: format!(
            "Silbo (continuous improvement) asks: the {department} starlings lacked the same know-how in {} work \
             orders; where should the song that gives it go?",
            gap.seen
        ),
        context: format!(
            "Silbo, the coach of continuous improvement, asks. Why it is asked: in {} work orders the {department} \
             starlings lacked know-how that none of the department's songs gives: {}. It showed up in {}. What it \
             improves: with the song in the library, the department's heads can give that know-how to every order \
             that needs it, so the next starlings do not have to work it out again and get it right the first \
             time.\n\nThe proposed song, «{}», as it would go into the library (keep its text word for word):\n\n{}",
            gap.seen,
            gap.title,
            if seen_in.is_empty() {
                "this project".to_owned()
            } else {
                seen_in.join(", ")
            },
            gap.name,
            gap.body
        ),
        kind: "process".into(),
        asked_by: SONG_ASKER.into(),
        recommendation: "The gap showed up in this project: the song helps here from the next order on, and no \
                         other project's library changes."
            .into(),
        options: vec![
            option(
                "Add it to this project",
                format!("The song joins this project's library, in the {department} department."),
                format!(
                    "The {department} heads of this project can put «{}» on their work orders from the next one on; \
                     other projects do not see it.",
                    gap.name
                ),
                "It helps from the next order on; only this project's library changes",
                "Other projects that lack the same know-how do not get it",
                0,
            ),
            option(
                "Add it to every project",
                format!("The song joins the house library, in the {department} department of every project."),
                format!(
                    "Every project's {department} heads can put «{}» on their work orders; a project can still veto \
                     it.",
                    gap.name
                ),
                "One song for every project that needs this know-how",
                "Projects that work another way see it among their songs",
                1,
            ),
            option(
                "Not now",
                "The song stays out of this project's library.".into(),
                "No song is added. If an earlier answer added it, it leaves this project's library, and every \
                 project's too unless other projects already use it. This decision stays in Decisions and its \
                 answer can be changed later."
                    .into(),
                "Nothing new in the library",
                "The starlings keep lacking this know-how",
                2,
            ),
        ],
        ..Default::default()
    }
}

/// The department's gaps of a project for the coach's prompt (see [`SongStore::coach_song_gaps`]). Gaps that cannot
/// be read are logged and leave the coach without them rather than without its prompt.
pub async fn coach_gaps_or_none(
    store: &impl SongStore,
    project: i64,
    department: &str,
) -> CoachGaps {
    match store.coach_song_gaps(project, department).await {
        Ok(gaps) => gaps,
        Err(e) => {
            crate::steps::note(format!(
                "song gaps of project {project} not read for its coach: {e}"
            ));
            CoachGaps::default()
        }
    }
}

/// The (reference, name) of the songs a department's heads may pick in a project, for the coach's prompt. A library
/// that cannot be read is logged and leaves the coach without songs rather than without its prompt.
pub async fn department_songs_or_none(
    store: &impl SongStore,
    project: i64,
    department: &str,
) -> Vec<(String, String)> {
    match store.pickable_song_names(project, department).await {
        Ok(songs) => songs,
        Err(e) => {
            crate::steps::note(format!(
                "songs of project {project} not read for its coach: {e}"
            ));
            Vec::new()
        }
    }
}

/// Record the gap the coach reported for a work order; when it reaches its repeats, the decision it opened goes to
/// the lead to be written for the owner. A report of no gap records nothing.
pub async fn record_gap<S: Store>(
    st: &AppState<S>,
    project: i64,
    department: &str,
    task: i64,
    report: &GapReport,
) {
    match st
        .store
        .record_song_gap(project, department, task, report, now_ms())
        .await
    {
        Ok(Some(Recorded {
            gap,
            decision: Some(id),
        })) => {
            crate::steps::note(format!(
                "task {task}: song gap {gap} came back; decision {id} proposes its song"
            ));
            for k in ["projects", "decisions"] {
                st.emit(k, project, json!({}));
            }
            crate::drafts::spawn_writer(st.clone(), project);
        }
        Ok(_) => {}
        Err(e) => crate::steps::note(format!("task {task}: song gap not recorded: {e:?}")),
    }
}

/// The owner answered a decision about a gap's song: adding creates the song or moves the one it made before to the
/// chosen layer, leaving it out declines it (see [`SongStore::apply_song_choice`]). A song that stayed elsewhere than
/// chosen is said in the chat, with a button to the decision. An answer without an option applies nothing. False
/// when the decision is not about a gap.
pub async fn owner_chose<S: Store>(st: &AppState<S>, d: &Decision) -> bool {
    let gap = match st.store.song_gap_of(d.id).await {
        Ok(Some(gap)) => gap,
        Ok(None) => return false,
        Err(e) => {
            crate::steps::note(format!("decision {}: its song gap not read: {e}", d.id));
            return false;
        }
    };
    let effect = d
        .options
        .iter()
        .find(|o| Some(o.id) == d.chosen)
        .map(|o| o.effect.as_str())
        .unwrap_or_default();
    match st.store.apply_song_choice(gap.id, effect, now_ms()).await {
        Ok(applied) => {
            if applied.changed {
                crate::steps::note(format!(
                    "decision {}: the owner chose {effect} for song gap {}",
                    d.id, gap.id
                ));
                // The song may have moved to or from the house's layer, which every project (0) reads.
                for project in [d.project_id, 0] {
                    st.emit("songs", project, json!({}));
                }
            }
            if let Some(kept) = applied.kept {
                crate::steps::note(format!(
                    "decision {}: the song of gap {} stayed where it was ({})",
                    d.id,
                    gap.id,
                    kept.as_str()
                ));
                let body = format!("song_kept|{}|{}|{}", d.id, kept.as_str(), gap.name);
                let _ = st
                    .store
                    .add_message(d.project_id, "lead", "notice", &body)
                    .await;
                st.emit("messages", d.project_id, json!({}));
            }
        }
        Err(e) => crate::steps::note(format!(
            "decision {}: song gap {} not applied: {e:?}",
            d.id, gap.id
        )),
    }
    true
}
