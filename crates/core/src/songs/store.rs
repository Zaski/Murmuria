//! The songs library in the database: reading it at a layer, adding songs, writing and inheriting versions, and
//! vetoes. What a layer sees is worked out by the pure functions of the module.

use std::future::Future;

use serde::Deserialize;

use super::gaps::{DECLINED_IN_PROMPT, GAP_TITLE_MAX, GAPS_IN_PROMPT};
use super::{
    At, Author, BODY_MAX, Gap, GapKind, GapReport, History, Layer, NAME_MAX, NOTE_MAX, Recorded,
    Resolved, SONG_GAP_REPEATS, Song, Version, Veto, gap_decision, history, inherits, line,
    parse_reference, pickable, resolve,
};
use crate::db::{Sqlite, now_ms};
use crate::departments::{free_key, slug};
use crate::work::insert_decision;

/// A new song: its first version is written at the layer it starts at. A missing field reads as empty, so that it
/// is refused as not valid.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct NewSong {
    /// The department's key.
    pub department: String,
    pub name: String,
    pub body: String,
    pub note: String,
}

#[derive(Debug)]
pub enum SongError {
    /// No such song or project where it was asked.
    NotFound,
    /// The department of a new song is neither the house's nor the project's own.
    UnknownDepartment,
    /// The task is not one of the project's work orders.
    NotAnOrder,
    /// The work order has started: its songs are no longer changed for it alone.
    Started,
    /// The field that is not valid: reference, name, body, note, author or layer.
    Invalid(&'static str),
    /// The layer is where the song starts: there is nothing above it to inherit from.
    NothingAbove,
    /// The layer already takes its text from the layer above.
    AlreadyInherits,
    /// The department already has a song with that name where it would be seen.
    Exists,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for SongError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(e)
    }
}

pub trait SongStore: Clone + Send + Sync + 'static {
    /// Every song `at` sees, by department and position, vetoed ones included (and marked).
    fn songs(&self, at: At) -> impl Future<Output = Result<Vec<Resolved>, sqlx::Error>> + Send;
    /// One song as `at` sees it.
    fn song(
        &self,
        at: At,
        reference: &str,
    ) -> impl Future<Output = Result<Resolved, SongError>> + Send;
    /// The versions of the song's line at `at`'s layer, newest first.
    fn song_line(
        &self,
        at: At,
        reference: &str,
    ) -> impl Future<Output = Result<Vec<Version>, SongError>> + Send;
    /// Every song `at` sees as [`songs`](SongStore::songs) does, each with its lines from where it starts down to
    /// `at`. Refused like a write when the layer does not exist.
    fn song_histories(
        &self,
        at: At,
    ) -> impl Future<Output = Result<Vec<History>, SongError>> + Send;
    /// The reference of the song with that id, when `at` sees it.
    fn song_reference(
        &self,
        at: At,
        id: i64,
    ) -> impl Future<Output = Result<String, SongError>> + Send;
    /// Whether one of the project's work orders has started: it works or has ended, or it has had a run. False for
    /// a task that is not one of the project's work orders.
    fn order_started(
        &self,
        project: i64,
        task: i64,
    ) -> impl Future<Output = Result<bool, sqlx::Error>> + Send;
    /// The songs a head of the project may put on a work order: the project's library without its vetoed songs.
    fn head_songs(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<Resolved>, sqlx::Error>> + Send;
    /// The songs that reach the starlings of a work order: the order's references read at its layer, each once,
    /// without unknown or vetoed ones. Empty for a task that is no work order.
    fn order_songs(
        &self,
        task: i64,
    ) -> impl Future<Output = Result<Vec<Resolved>, sqlx::Error>> + Send;
    /// The song references a work order was written with and the project it belongs to, unread; None for a task that
    /// is no work order.
    fn order_song_refs(
        &self,
        task: i64,
    ) -> impl Future<Output = Result<Option<(i64, Vec<String>)>, sqlx::Error>> + Send;
    /// A house song (no project) or a project's own, with its first version.
    fn add_song(
        &self,
        project: Option<i64>,
        new: NewSong,
        by: Author,
    ) -> impl Future<Output = Result<Resolved, SongError>> + Send;
    /// A new version of the song's text in `at`'s line: from now on that layer has its own text.
    fn write_song(
        &self,
        at: At,
        reference: &str,
        body: &str,
        note: &str,
        by: Author,
    ) -> impl Future<Output = Result<Resolved, SongError>> + Send;
    /// A version that sends `at`'s line back to inheriting the text of the layer above.
    fn inherit_song(
        &self,
        at: At,
        reference: &str,
        note: &str,
        by: Author,
    ) -> impl Future<Output = Result<Resolved, SongError>> + Send;
    /// Veto (or lift the veto on) a song for a project or one of its work orders.
    fn veto_song(
        &self,
        at: At,
        reference: &str,
        vetoed: bool,
    ) -> impl Future<Output = Result<Resolved, SongError>> + Send;
    /// The (reference, name) of the songs of a department a project's heads may pick: the house's and the project's
    /// own, without those the project vetoed. Their texts are not resolved.
    fn pickable_song_names(
        &self,
        project: i64,
        department: &str,
    ) -> impl Future<Output = Result<Vec<(String, String)>, sqlx::Error>> + Send;
    /// A department's gaps of a project the coach is shown: the open and proposed ones (proposed first, then the
    /// newest open, at most [`GAPS_IN_PROMPT`]) and the titles of the newest declined ones (at most
    /// [`DECLINED_IN_PROMPT`]), each list oldest first.
    fn coach_song_gaps(
        &self,
        project: i64,
        department: &str,
    ) -> impl Future<Output = Result<CoachGaps, sqlx::Error>> + Send;
    /// Record the gap the coach reported for a work order (`task`), in one transaction. A new gap is seen once; a
    /// repeat of an open gap of the same project and department counts the order once more (never the same order
    /// twice); a repeat of one already proposed, adopted or declined records nothing (its question is asked or
    /// answered), and one that names no gap of theirs counts as new. An open gap that reaches [`SONG_GAP_REPEATS`]
    /// orders becomes proposed, with the decision that asks about its song. None when nothing was recorded.
    fn record_song_gap(
        &self,
        project: i64,
        department: &str,
        task: i64,
        report: &GapReport,
        now: i64,
    ) -> impl Future<Output = Result<Option<Recorded>, SongError>> + Send;
    /// The gap a decision asks about, if it asks about one.
    fn song_gap_of(
        &self,
        decision: i64,
    ) -> impl Future<Output = Result<Option<Gap>, sqlx::Error>> + Send;
    /// Apply the owner's choice on a gap's decision, in one transaction. `add_song_project` or `add_song_global`
    /// adopts it: its song is added at that layer, or the song it added before has its project veto lifted and moves
    /// to that layer. `drop_song` declines it: a song it added is vetoed for the project, and one added to every
    /// project first moves back into this one, so that it leaves the library. Any other effect changes nothing.
    ///
    /// A song that cannot go where the owner chose stays where it is and says why in [`Applied::kept`]; when that
    /// is another option's layer, the decision's chosen option becomes that one.
    fn apply_song_choice(
        &self,
        gap: i64,
        effect: &str,
        now: i64,
    ) -> impl Future<Output = Result<Applied, SongError>> + Send;
}

/// The gaps the coach is shown: (id, title) of the open and proposed ones, and the titles of declined ones.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoachGaps {
    pub open: Vec<(i64, String)>,
    pub declined: Vec<String>,
}

/// Why a gap's song stayed where it was rather than where the owner chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// Every project was chosen, but the department is the project's own: the song stays in the project.
    Own,
    /// Every project was chosen, but another song of the department has the same name or key.
    Clash,
    /// This project was chosen for a song in every project, but other projects already use it.
    Used,
    /// Leaving it out took it out of this project, but other projects already use it and keep it.
    Elsewhere,
}

impl Kept {
    pub fn as_str(self) -> &'static str {
        match self {
            Kept::Own => "own",
            Kept::Clash => "clash",
            Kept::Used => "used",
            Kept::Elsewhere => "elsewhere",
        }
    }

    /// The effect of the option that says where the song is, when that is not where the owner chose.
    fn effect(self) -> Option<&'static str> {
        match self {
            Kept::Own | Kept::Clash => Some("add_song_project"),
            Kept::Used => Some("add_song_global"),
            Kept::Elsewhere => None,
        }
    }
}

/// What applying the owner's choice on a gap did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Applied {
    /// Whether the library changed.
    pub changed: bool,
    /// Set when the song did not go where the owner chose.
    pub kept: Option<Kept>,
}

/// A song with everything the asked layer needs to resolve it.
struct Entry {
    song: Song,
    versions: Vec<Version>,
    vetoes: Vec<Veto>,
}

#[derive(sqlx::FromRow)]
struct SongRow {
    id: i64,
    project_id: Option<i64>,
    department: String,
    key: String,
    name: String,
    origin: String,
}

#[derive(sqlx::FromRow)]
struct VersionRow {
    song_id: i64,
    project_id: Option<i64>,
    task_id: Option<i64>,
    version: i64,
    body: String,
    inherit: bool,
    author: String,
    note: String,
    created_at: i64,
}

fn author(s: &str) -> Author {
    Author::parse(s).unwrap_or(Author::Owner)
}

fn layer_of(project: Option<i64>, task: Option<i64>) -> Layer {
    match (project, task) {
        (None, _) => Layer::Global,
        (Some(_), None) => Layer::Project,
        (Some(_), Some(_)) => Layer::Order,
    }
}

/// Trimmed, non-empty and at most `max` characters.
fn text<'a>(s: &'a str, max: usize, field: &'static str) -> Result<&'a str, SongError> {
    let t = s.trim();
    if t.is_empty() || t.chars().count() > max {
        return Err(SongError::Invalid(field));
    }
    Ok(t)
}

fn valid_note(s: &str) -> Result<&str, SongError> {
    let t = s.trim();
    if t.chars().count() > NOTE_MAX {
        return Err(SongError::Invalid("note"));
    }
    Ok(t)
}

/// The seed only writes from the migrations.
fn writer(by: Author) -> Result<Author, SongError> {
    if by == Author::Seed {
        return Err(SongError::Invalid("author"));
    }
    Ok(by)
}

type Tx<'a> = sqlx::Transaction<'a, sqlx::Sqlite>;

/// The songs of a department a new song's name and key must not clash with: a house song (no project) is seen by
/// every project, so it must not clash with any project's own; a project's own must not clash with the house's or
/// its other own songs. Binds ?1 the department and ?2 the project (0 for the house).
macro_rules! scope {
    () => {
        "department_id = ?1 AND (?2 = 0 OR project_id IS NULL OR project_id = ?2)"
    };
}

/// Whether the department already has a song of that name where a new one at `project` would be seen.
async fn name_taken(
    tx: &mut Tx<'_>,
    department: i64,
    project: Option<i64>,
    name: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(concat!(
        "SELECT EXISTS (SELECT 1 FROM songs WHERE ",
        scope!(),
        " AND lower(trim(name)) = lower(?3))"
    ))
    .bind(department)
    .bind(project.unwrap_or(0))
    .bind(name)
    .fetch_one(&mut **tx)
    .await
}

/// A new song of the department, last in its list, with its first version: (name, body, note), already checked.
async fn insert_song(
    tx: &mut Tx<'_>,
    department: i64,
    project: Option<i64>,
    (name, body, note): (&str, &str, &str),
    by: Author,
    now: i64,
) -> Result<i64, sqlx::Error> {
    let pid = project.unwrap_or(0);
    let taken: Vec<String> = sqlx::query_scalar(concat!("SELECT key FROM songs WHERE ", scope!()))
        .bind(department)
        .bind(pid)
        .fetch_all(&mut **tx)
        .await?;
    let key = free_key(&slug(name), &taken);
    let id: i64 = sqlx::query_scalar(concat!(
        "INSERT INTO songs(department_id, project_id, key, name, position, origin, created_at)
         VALUES (?1, ?3, ?4, ?5, (SELECT coalesce(max(position), 0) + 1 FROM songs WHERE ",
        scope!(),
        "), ?6, ?7)
         RETURNING id"
    ))
    .bind(department)
    .bind(pid)
    .bind(project)
    .bind(&key)
    .bind(name)
    .bind(by.as_str())
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO song_versions(song_id, project_id, task_id, version, body, inherit, author, note, created_at)
         VALUES (?, ?, NULL, 1, ?, 0, ?, ?, ?)",
    )
    .bind(id)
    .bind(project)
    .bind(body)
    .bind(by.as_str())
    .bind(note)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    Ok(id)
}

/// The first `max` characters of the trimmed text, trimmed again.
fn cut(s: &str, max: usize) -> String {
    s.trim()
        .chars()
        .take(max)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// A new gap's title, song name and text, if it has all three, the text fits and holds nothing the lookout flags
/// (no secret, personal path or private data goes into a song).
fn new_gap(report: &GapReport) -> Result<(String, String, String), SongError> {
    let title = cut(&report.title, GAP_TITLE_MAX);
    let name = cut(&report.song_name, NAME_MAX);
    if title.is_empty() {
        return Err(SongError::Invalid("title"));
    }
    if name.is_empty() {
        return Err(SongError::Invalid("name"));
    }
    let body = text(&report.song_text, BODY_MAX, "body")?.to_owned();
    for (field, t) in [("title", &title), ("name", &name), ("body", &body)] {
        if !murmuria_lookout::scan_text("song.md", t).is_empty() {
            return Err(SongError::Invalid(field));
        }
    }
    Ok((title, name, body))
}

/// The columns of [`Gap`] (a literal, for `concat!`).
macro_rules! gap_columns {
    () => {
        "id, project_id, department, title, name, body, seen, tasks, state, decision_id, song_id"
    };
}

async fn gap_by_id(tx: &mut Tx<'_>, id: i64) -> Result<Option<Gap>, sqlx::Error> {
    sqlx::query_as(concat!(
        "SELECT ",
        gap_columns!(),
        " FROM song_gaps WHERE id = ?"
    ))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
}

/// The department a gap belongs to, as its project sees it (its own one before the house's of the same key): (id,
/// name, whether it is the house's).
async fn gap_department(
    tx: &mut Tx<'_>,
    gap: &Gap,
) -> Result<Option<(i64, String, bool)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, name, project_id IS NULL FROM departments WHERE key = ? AND (project_id IS NULL OR project_id = ?)
         ORDER BY project_id IS NULL LIMIT 1",
    )
    .bind(&gap.department)
    .bind(gap.project_id)
    .fetch_optional(&mut **tx)
    .await
}

/// Open the decision about a gap's song, as a hidden draft for the lead to write, and mark the gap proposed.
async fn propose_gap(tx: &mut Tx<'_>, gap: &Gap, task: i64, now: i64) -> Result<i64, sqlx::Error> {
    let department = gap_department(tx, gap)
        .await?
        .map(|(_, name, _)| name)
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| gap.department.clone());
    let mut orders = Vec::new();
    for id in gap.task_ids() {
        let title: Option<String> = sqlx::query_scalar("SELECT title FROM tasks WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await?;
        if let Some(title) = title {
            orders.push((id, title));
        }
    }
    let d = gap_decision(gap, &department, &orders);
    let id = insert_decision(tx, gap.project_id, &d, now).await?;
    // A hidden draft until the lead has written it for the owner (`crate::drafts`); it blocks nothing.
    let draft = crate::drafts::DecisionDraft {
        task_id: task,
        text: String::new(),
        decision: d,
        ruling: false,
        refusal: false,
        // The owner approves this text as the song: the lead quotes it word for word.
        verbatim: gap.body.clone(),
    };
    sqlx::query("UPDATE decisions SET weight = 'normal', drafting = 1, draft = ? WHERE id = ?")
        .bind(serde_json::to_string(&draft).unwrap_or_default())
        .bind(id)
        .execute(&mut **tx)
        .await?;
    sqlx::query(
        "UPDATE song_gaps SET state = 'proposed', decision_id = ?, updated_at = ? WHERE id = ?",
    )
    .bind(id)
    .bind(now)
    .bind(gap.id)
    .execute(&mut **tx)
    .await?;
    Ok(id)
}

/// Put a gap's song in the library: at the project's layer, or the house's when `global` and the department is the
/// house's (a project's own department has no house layer, so its song stays in the project, and that is said). A
/// name already taken gets a number. Returns the song's id.
async fn adopt_gap(
    tx: &mut Tx<'_>,
    gap: &Gap,
    global: bool,
    now: i64,
) -> Result<(i64, Option<Kept>), SongError> {
    let (department, _, house) = gap_department(tx, gap).await?.ok_or(SongError::NotFound)?;
    let kept = (global && !house).then_some(Kept::Own);
    let project = (!global || kept.is_some()).then_some(gap.project_id);
    let base = cut(&gap.name, NAME_MAX);
    let mut name = base.clone();
    let mut n = 1;
    while name_taken(tx, department, project, &name).await? {
        n += 1;
        let suffix = format!(" {n}");
        name = format!("{}{suffix}", cut(&base, NAME_MAX - suffix.chars().count()));
    }
    let note = gap
        .decision_id
        .map(|d| format!("Proposed by Silbo in decision {d}"))
        .unwrap_or_default();
    let song = insert_song(
        tx,
        department,
        project,
        (&name, &gap.body, &note),
        Author::Silbo,
        now,
    )
    .await?;
    Ok((song, kept))
}

/// Move a gap's song to the house's layer (`global`) or its project's. False when it already is there; a song that
/// cannot move stays and says why. A song removed from the library stays removed.
async fn place_song(
    tx: &mut Tx<'_>,
    gap: &Gap,
    song: i64,
    global: bool,
) -> Result<(bool, Option<Kept>), sqlx::Error> {
    let at: Option<(i64, Option<i64>)> =
        sqlx::query_as("SELECT department_id, project_id FROM songs WHERE id = ?")
            .bind(song)
            .fetch_optional(&mut **tx)
            .await?;
    match at {
        Some((department, Some(project))) if global => {
            to_house(tx, department, project, song).await
        }
        Some((_, None)) if !global => to_project(tx, gap.project_id, song).await,
        _ => Ok((false, None)),
    }
}

/// A project's own song becomes the house's, with its project line as the global line: only in a house department,
/// and only when no other song of the department (in any project) has its name or key.
async fn to_house(
    tx: &mut Tx<'_>,
    department: i64,
    project: i64,
    song: i64,
) -> Result<(bool, Option<Kept>), sqlx::Error> {
    let house: bool = sqlx::query_scalar("SELECT project_id IS NULL FROM departments WHERE id = ?")
        .bind(department)
        .fetch_one(&mut **tx)
        .await?;
    if !house {
        return Ok((false, Some(Kept::Own)));
    }
    let clash: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM songs o JOIN songs s ON s.id = ?2
                        WHERE o.department_id = ?1 AND o.id != s.id
                          AND (o.key = s.key OR lower(trim(o.name)) = lower(trim(s.name))))",
    )
    .bind(department)
    .bind(song)
    .fetch_one(&mut **tx)
    .await?;
    if clash {
        return Ok((false, Some(Kept::Clash)));
    }
    // The project line moves up; the project's order lines stay where they are, under the global one now.
    sqlx::query(
        "UPDATE song_versions SET project_id = NULL WHERE song_id = ? AND project_id = ? AND task_id IS NULL",
    )
    .bind(song)
    .bind(project)
    .execute(&mut **tx)
    .await?;
    sqlx::query("UPDATE songs SET project_id = NULL WHERE id = ?")
        .bind(song)
        .execute(&mut **tx)
        .await?;
    Ok((true, None))
}

/// Far above any version number, to renumber a line without two versions sharing a number on the way.
const RENUMBER: i64 = 1 << 40;

/// A house song becomes `project`'s own, only when no other project uses it (a version or veto there, or one of
/// its work orders naming it). Its global line joins the project's line, which keeps its versions, so the project
/// goes on reading the text it read: after the global versions, or before them when its newest version inherits.
async fn to_project(
    tx: &mut Tx<'_>,
    project: i64,
    song: i64,
) -> Result<(bool, Option<Kept>), sqlx::Error> {
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM song_versions WHERE song_id = ?1 AND project_id != ?2)
             OR EXISTS (SELECT 1 FROM song_vetoes WHERE song_id = ?1 AND project_id != ?2)
             OR EXISTS (SELECT 1 FROM work_orders w JOIN tasks t ON t.id = w.task_id
                          JOIN songs s ON s.id = ?1 JOIN departments d ON d.id = s.department_id
                        WHERE t.project_id != ?2
                          AND instr(' ' || w.songs || ' ', ' ' || d.key || '.' || s.key || ' ') > 0)",
    )
    .bind(song)
    .bind(project)
    .fetch_one(&mut **tx)
    .await?;
    if used {
        return Ok((false, Some(Kept::Used)));
    }
    let own: Option<(i64, bool)> = sqlx::query_as(
        "SELECT version, inherit FROM song_versions WHERE song_id = ? AND project_id = ? AND task_id IS NULL
         ORDER BY version DESC LIMIT 1",
    )
    .bind(song)
    .bind(project)
    .fetch_optional(&mut **tx)
    .await?;
    match own {
        None => {}
        // The project read the global text: the global versions come last, newest of all (moved in the same step,
        // so that no number is taken twice on the way).
        Some((newest, true)) => {
            sqlx::query(
                "UPDATE song_versions SET project_id = ?2, version = version + ?3
                 WHERE song_id = ?1 AND project_id IS NULL",
            )
            .bind(song)
            .bind(project)
            .bind(newest)
            .execute(&mut **tx)
            .await?;
        }
        // The project read its own text: its versions come after the global ones.
        Some(_) => {
            let global: i64 = sqlx::query_scalar(
                "SELECT coalesce(max(version), 0) FROM song_versions WHERE song_id = ? AND project_id IS NULL",
            )
            .bind(song)
            .fetch_one(&mut **tx)
            .await?;
            for shift in [RENUMBER, global - RENUMBER] {
                sqlx::query(
                    "UPDATE song_versions SET version = version + ?3
                     WHERE song_id = ?1 AND project_id = ?2 AND task_id IS NULL",
                )
                .bind(song)
                .bind(project)
                .bind(shift)
                .execute(&mut **tx)
                .await?;
            }
        }
    }
    sqlx::query("UPDATE song_versions SET project_id = ? WHERE song_id = ? AND project_id IS NULL")
        .bind(project)
        .bind(song)
        .execute(&mut **tx)
        .await?;
    sqlx::query("UPDATE songs SET project_id = ? WHERE id = ?")
        .bind(project)
        .bind(song)
        .execute(&mut **tx)
        .await?;
    Ok((true, None))
}

impl Sqlite {
    /// The songs `at` sees, with their versions on the lines up to `at` and the vetoes that concern it.
    async fn song_library(&self, at: At) -> Result<Vec<Entry>, sqlx::Error> {
        let pid = at.project().unwrap_or(0);
        let tid = at.task().unwrap_or(0);
        let songs: Vec<SongRow> = sqlx::query_as(
            "SELECT s.id, s.project_id, d.key AS department, s.key, s.name, s.origin
             FROM songs s JOIN departments d ON d.id = s.department_id
             WHERE (s.project_id IS NULL OR s.project_id = ?1) AND (d.project_id IS NULL OR d.project_id = ?1)
             ORDER BY CASE d.area WHEN 'coordinate' THEN 0 WHEN 'create' THEN 1 WHEN 'care' THEN 2 ELSE 3 END,
                      d.position, d.project_id IS NOT NULL, d.id, s.position, s.project_id IS NOT NULL, s.id",
        )
        .bind(pid)
        .fetch_all(&self.pool)
        .await?;
        let versions: Vec<VersionRow> = sqlx::query_as(
            "SELECT v.song_id, v.project_id, v.task_id, v.version, v.body, v.inherit, v.author, v.note, v.created_at
             FROM song_versions v JOIN songs s ON s.id = v.song_id
             WHERE (s.project_id IS NULL OR s.project_id = ?1)
               AND (v.project_id IS NULL OR (v.project_id = ?1 AND (v.task_id IS NULL OR v.task_id = ?2)))",
        )
        .bind(pid)
        .bind(tid)
        .fetch_all(&self.pool)
        .await?;
        let vetoes: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT song_id, project_id, task_id FROM song_vetoes WHERE project_id = ? AND task_id IN (0, ?)",
        )
        .bind(pid)
        .bind(tid)
        .fetch_all(&self.pool)
        .await?;
        let mut entries: Vec<Entry> = songs
            .into_iter()
            .map(|r| Entry {
                song: Song {
                    id: r.id,
                    department: r.department,
                    key: r.key,
                    name: r.name,
                    project: r.project_id,
                    origin: author(&r.origin),
                },
                versions: Vec::new(),
                vetoes: Vec::new(),
            })
            .collect();
        for v in versions {
            if let Some(e) = entries.iter_mut().find(|e| e.song.id == v.song_id) {
                e.versions.push(Version {
                    layer: layer_of(v.project_id, v.task_id),
                    project: v.project_id,
                    task: v.task_id,
                    version: v.version,
                    body: v.body,
                    inherit: v.inherit,
                    author: author(&v.author),
                    note: v.note,
                    created_at: v.created_at,
                });
            }
        }
        for (song, project, task) in vetoes {
            if let Some(e) = entries.iter_mut().find(|e| e.song.id == song) {
                e.vetoes.push(Veto { project, task });
            }
        }
        Ok(entries)
    }

    /// The song a reference names where `at` reads.
    async fn song_entry(&self, at: At, reference: &str) -> Result<Entry, SongError> {
        let (department, key) =
            parse_reference(reference).ok_or(SongError::Invalid("reference"))?;
        self.song_library(at)
            .await?
            .into_iter()
            .find(|e| e.song.department == department && e.song.key == key)
            .ok_or(SongError::NotFound)
    }

    /// A layer that can be read or written: its project exists (else not found), and its task is one of that
    /// project's work orders (else not an order).
    async fn check_at(&self, at: At) -> Result<(), SongError> {
        let Some(p) = at.project() else {
            return Ok(());
        };
        let project: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM projects WHERE id = ?)")
                .bind(p)
                .fetch_one(&self.pool)
                .await?;
        if !project {
            return Err(SongError::NotFound);
        }
        let Some(t) = at.task() else {
            return Ok(());
        };
        let order: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM work_orders w JOIN tasks t ON t.id = w.task_id
                            WHERE w.task_id = ? AND t.project_id = ?)",
        )
        .bind(t)
        .bind(p)
        .fetch_one(&self.pool)
        .await?;
        if order {
            Ok(())
        } else {
            Err(SongError::NotAnOrder)
        }
    }

    /// The next version of `at`'s line, numbered after its newest: its own text, or with none it inherits.
    async fn add_version(
        &self,
        song: i64,
        at: At,
        body: Option<&str>,
        note: &str,
        by: Author,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO song_versions(song_id, project_id, task_id, version, body, inherit, author, note, created_at)
             VALUES (?1, ?2, ?3,
                     (SELECT coalesce(max(version), 0) + 1 FROM song_versions
                      WHERE song_id = ?1 AND coalesce(project_id, 0) = coalesce(?2, 0)
                        AND coalesce(task_id, 0) = coalesce(?3, 0)),
                     ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(song)
        .bind(at.project())
        .bind(at.task())
        .bind(body.unwrap_or(""))
        .bind(body.is_none())
        .bind(by.as_str())
        .bind(note)
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

impl SongStore for Sqlite {
    async fn songs(&self, at: At) -> Result<Vec<Resolved>, sqlx::Error> {
        Ok(self
            .song_library(at)
            .await?
            .iter()
            .filter_map(|e| resolve(&e.song, &e.versions, &e.vetoes, at))
            .collect())
    }

    async fn song(&self, at: At, reference: &str) -> Result<Resolved, SongError> {
        let e = self.song_entry(at, reference).await?;
        resolve(&e.song, &e.versions, &e.vetoes, at).ok_or(SongError::NotFound)
    }

    async fn song_line(&self, at: At, reference: &str) -> Result<Vec<Version>, SongError> {
        let e = self.song_entry(at, reference).await?;
        Ok(line(&e.versions, at))
    }

    async fn song_histories(&self, at: At) -> Result<Vec<History>, SongError> {
        self.check_at(at).await?;
        Ok(self
            .song_library(at)
            .await?
            .iter()
            .filter_map(|e| history(&e.song, &e.versions, &e.vetoes, at))
            .collect())
    }

    async fn song_reference(&self, at: At, id: i64) -> Result<String, SongError> {
        let reference: Option<String> = sqlx::query_scalar(
            "SELECT d.key || '.' || s.key FROM songs s JOIN departments d ON d.id = s.department_id
             WHERE s.id = ?1 AND (s.project_id IS NULL OR s.project_id = ?2)
               AND (d.project_id IS NULL OR d.project_id = ?2)",
        )
        .bind(id)
        .bind(at.project().unwrap_or(0))
        .fetch_optional(&self.pool)
        .await?;
        reference.ok_or(SongError::NotFound)
    }

    async fn order_started(&self, project: i64, task: i64) -> Result<bool, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM work_orders w JOIN tasks t ON t.id = w.task_id
                            WHERE w.task_id = ?1 AND t.project_id = ?2
                              AND (t.state NOT IN ('todo', 'paused', 'blocked')
                                   OR EXISTS (SELECT 1 FROM runs r WHERE r.task_id = t.id)))",
        )
        .bind(task)
        .bind(project)
        .fetch_one(&self.pool)
        .await
    }

    async fn head_songs(&self, project: i64) -> Result<Vec<Resolved>, sqlx::Error> {
        Ok(pickable(&self.songs(At::Project(project)).await?))
    }

    async fn order_songs(&self, task: i64) -> Result<Vec<Resolved>, sqlx::Error> {
        let Some((project, refs)) = self.order_song_refs(task).await? else {
            return Ok(Vec::new());
        };
        if refs.is_empty() {
            return Ok(Vec::new());
        }
        let library = self.songs(At::Order(project, task)).await?;
        Ok(super::order_songs(&refs, &library))
    }

    async fn order_song_refs(&self, task: i64) -> Result<Option<(i64, Vec<String>)>, sqlx::Error> {
        let row: Option<(i64, String)> = sqlx::query_as(
            "SELECT t.project_id, w.songs FROM work_orders w JOIN tasks t ON t.id = w.task_id WHERE w.task_id = ?",
        )
        .bind(task)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(project, refs)| {
            (
                project,
                refs.split_whitespace().map(str::to_owned).collect(),
            )
        }))
    }

    async fn add_song(
        &self,
        project: Option<i64>,
        new: NewSong,
        by: Author,
    ) -> Result<Resolved, SongError> {
        let by = writer(by)?;
        let name = text(&new.name, NAME_MAX, "name")?;
        let body = text(&new.body, BODY_MAX, "body")?;
        let note = valid_note(&new.note)?;
        let at = project.map_or(At::Global, At::Project);
        self.check_at(at).await?;
        let pid = project.unwrap_or(0);
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let department: i64 = sqlx::query_scalar(
            "SELECT id FROM departments WHERE key = ? AND (project_id IS NULL OR project_id = ?)",
        )
        .bind(new.department.trim())
        .bind(pid)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(SongError::UnknownDepartment)?;
        if name_taken(&mut tx, department, project, name).await? {
            return Err(SongError::Exists);
        }
        let id = insert_song(
            &mut tx,
            department,
            project,
            (name, body, note),
            by,
            now_ms(),
        )
        .await?;
        tx.commit().await?;
        let reference: String = sqlx::query_scalar(
            "SELECT d.key || '.' || s.key FROM songs s JOIN departments d ON d.id = s.department_id WHERE s.id = ?",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await?;
        self.song(at, &reference).await
    }

    async fn write_song(
        &self,
        at: At,
        reference: &str,
        body: &str,
        note: &str,
        by: Author,
    ) -> Result<Resolved, SongError> {
        let by = writer(by)?;
        let body = text(body, BODY_MAX, "body")?;
        let note = valid_note(note)?;
        self.check_at(at).await?;
        let e = self.song_entry(at, reference).await?;
        self.add_version(e.song.id, at, Some(body), note, by)
            .await?;
        self.song(at, reference).await
    }

    async fn inherit_song(
        &self,
        at: At,
        reference: &str,
        note: &str,
        by: Author,
    ) -> Result<Resolved, SongError> {
        let by = writer(by)?;
        let note = valid_note(note)?;
        self.check_at(at).await?;
        let e = self.song_entry(at, reference).await?;
        if at.layer() <= e.song.starts_at() {
            return Err(SongError::NothingAbove);
        }
        if inherits(&e.versions, at) {
            return Err(SongError::AlreadyInherits);
        }
        self.add_version(e.song.id, at, None, note, by).await?;
        self.song(at, reference).await
    }

    async fn veto_song(
        &self,
        at: At,
        reference: &str,
        vetoed: bool,
    ) -> Result<Resolved, SongError> {
        let Some(project) = at.project() else {
            return Err(SongError::Invalid("layer"));
        };
        self.check_at(at).await?;
        let e = self.song_entry(at, reference).await?;
        let task = at.task().unwrap_or(0);
        if vetoed {
            sqlx::query(
                "INSERT OR IGNORE INTO song_vetoes(song_id, project_id, task_id, created_at) VALUES (?, ?, ?, ?)",
            )
            .bind(e.song.id)
            .bind(project)
            .bind(task)
            .bind(now_ms())
            .execute(&self.pool)
            .await?;
        } else {
            sqlx::query(
                "DELETE FROM song_vetoes WHERE song_id = ? AND project_id = ? AND task_id = ?",
            )
            .bind(e.song.id)
            .bind(project)
            .bind(task)
            .execute(&self.pool)
            .await?;
        }
        self.song(at, reference).await
    }

    async fn pickable_song_names(
        &self,
        project: i64,
        department: &str,
    ) -> Result<Vec<(String, String)>, sqlx::Error> {
        sqlx::query_as(
            "SELECT d.key || '.' || s.key, s.name
             FROM songs s JOIN departments d ON d.id = s.department_id
             WHERE d.key = ?2 AND (d.project_id IS NULL OR d.project_id = ?1)
               AND (s.project_id IS NULL OR s.project_id = ?1)
               AND NOT EXISTS (SELECT 1 FROM song_vetoes v WHERE v.song_id = s.id AND v.project_id = ?1 AND v.task_id = 0)
             ORDER BY d.project_id IS NOT NULL, s.position, s.project_id IS NOT NULL, s.id",
        )
        .bind(project)
        .bind(department.trim())
        .fetch_all(&self.pool)
        .await
    }

    async fn coach_song_gaps(
        &self,
        project: i64,
        department: &str,
    ) -> Result<CoachGaps, sqlx::Error> {
        let rows: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT id, title, state FROM (
               SELECT id, title, state FROM song_gaps
               WHERE project_id = ?1 AND department = ?2 AND state IN ('open', 'proposed')
               ORDER BY state = 'proposed' DESC, id DESC LIMIT ?3)
             UNION ALL
             SELECT id, title, state FROM (
               SELECT id, title, state FROM song_gaps
               WHERE project_id = ?1 AND department = ?2 AND state = 'declined'
               ORDER BY id DESC LIMIT ?4)
             ORDER BY id",
        )
        .bind(project)
        .bind(department.trim())
        .bind(GAPS_IN_PROMPT)
        .bind(DECLINED_IN_PROMPT)
        .fetch_all(&self.pool)
        .await?;
        let mut gaps = CoachGaps::default();
        for (id, title, state) in rows {
            if state == "declined" {
                gaps.declined.push(title);
            } else {
                gaps.open.push((id, title));
            }
        }
        Ok(gaps)
    }

    async fn record_song_gap(
        &self,
        project: i64,
        department: &str,
        task: i64,
        report: &GapReport,
        now: i64,
    ) -> Result<Option<Recorded>, SongError> {
        // A guard for callers that do not check the kind first.
        if report.kind == GapKind::None {
            return Ok(None);
        }
        let department = department.trim();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let repeated: Option<Gap> = if report.kind == GapKind::Repeat && report.repeat_of > 0 {
            sqlx::query_as(concat!(
                "SELECT ",
                gap_columns!(),
                " FROM song_gaps WHERE id = ? AND project_id = ? AND department = ?"
            ))
            .bind(report.repeat_of)
            .bind(project)
            .bind(department)
            .fetch_optional(&mut *tx)
            .await?
        } else {
            None
        };
        let id = match repeated {
            // Its question is asked or answered already: the repeat changes nothing.
            Some(g) if g.state != "open" => return Ok(None),
            // The same order reported twice counts once.
            Some(g) if g.task_ids().contains(&task) => {
                return Ok(Some(Recorded {
                    gap: g.id,
                    decision: None,
                }));
            }
            Some(g) => {
                sqlx::query(
                    "UPDATE song_gaps SET seen = seen + 1, tasks = trim(tasks || ' ' || ?), updated_at = ?
                     WHERE id = ?",
                )
                .bind(task.to_string())
                .bind(now)
                .bind(g.id)
                .execute(&mut *tx)
                .await?;
                g.id
            }
            None => {
                let (title, name, body) = new_gap(report)?;
                sqlx::query_scalar(
                    "INSERT INTO song_gaps(project_id, department, title, name, body, seen, tasks, state, created_at,
                       updated_at)
                     VALUES (?, ?, ?, ?, ?, 1, ?, 'open', ?, ?) RETURNING id",
                )
                .bind(project)
                .bind(department)
                .bind(title)
                .bind(name)
                .bind(body)
                .bind(task.to_string())
                .bind(now)
                .bind(now)
                .fetch_one(&mut *tx)
                .await?
            }
        };
        let gap = gap_by_id(&mut tx, id).await?.ok_or(SongError::NotFound)?;
        let decision = if gap.state == "open" && gap.seen >= SONG_GAP_REPEATS {
            Some(propose_gap(&mut tx, &gap, task, now).await?)
        } else {
            None
        };
        tx.commit().await?;
        Ok(Some(Recorded { gap: id, decision }))
    }

    async fn song_gap_of(&self, decision: i64) -> Result<Option<Gap>, sqlx::Error> {
        sqlx::query_as(concat!(
            "SELECT ",
            gap_columns!(),
            " FROM song_gaps WHERE decision_id = ?"
        ))
        .bind(decision)
        .fetch_optional(&self.pool)
        .await
    }

    async fn apply_song_choice(
        &self,
        gap: i64,
        effect: &str,
        now: i64,
    ) -> Result<Applied, SongError> {
        // Some(global) adds the song, None leaves it out.
        let add = match effect {
            "add_song_project" => Some(false),
            "add_song_global" => Some(true),
            "drop_song" => None,
            _ => return Ok(Applied::default()),
        };
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let g = gap_by_id(&mut tx, gap).await?.ok_or(SongError::NotFound)?;
        let (state, song, applied) = match (add, g.song_id) {
            (Some(global), None) => {
                let (song, kept) = adopt_gap(&mut tx, &g, global, now).await?;
                let applied = Applied {
                    changed: true,
                    kept,
                };
                ("adopted", Some(song), applied)
            }
            // Added before: its project veto (if it was left out since) goes, and it moves to the chosen layer.
            (Some(global), Some(song)) => {
                let lifted = sqlx::query(
                    "DELETE FROM song_vetoes WHERE song_id = ? AND project_id = ? AND task_id = 0",
                )
                .bind(song)
                .bind(g.project_id)
                .execute(&mut *tx)
                .await?
                .rows_affected()
                    > 0;
                let (moved, kept) = place_song(&mut tx, &g, song, global).await?;
                let applied = Applied {
                    changed: lifted || moved,
                    kept,
                };
                ("adopted", Some(song), applied)
            }
            // Added before: it leaves the project, and every project when it moves back into this one.
            (None, Some(song)) if g.state == "adopted" => {
                let (_, kept) = place_song(&mut tx, &g, song, false).await?;
                sqlx::query(
                    "INSERT OR IGNORE INTO song_vetoes(song_id, project_id, task_id, created_at)
                     VALUES (?, ?, 0, ?)",
                )
                .bind(song)
                .bind(g.project_id)
                .bind(now)
                .execute(&mut *tx)
                .await?;
                let applied = Applied {
                    changed: true,
                    kept: kept.map(|_| Kept::Elsewhere),
                };
                ("declined", Some(song), applied)
            }
            (None, _) if g.state == "declined" => return Ok(Applied::default()),
            (None, song) => ("declined", song, Applied::default()),
        };
        sqlx::query("UPDATE song_gaps SET state = ?, song_id = ?, updated_at = ? WHERE id = ?")
            .bind(state)
            .bind(song)
            .bind(now)
            .bind(g.id)
            .execute(&mut *tx)
            .await?;
        // The song is not where the chosen option says: the option that says where it is becomes the chosen one.
        if let (Some(effect), Some(decision)) = (applied.kept.and_then(Kept::effect), g.decision_id)
        {
            sqlx::query(
                "UPDATE decisions SET chosen = coalesce(
                   (SELECT id FROM decision_options WHERE decision_id = ?1 AND effect = ?2 ORDER BY id LIMIT 1),
                   chosen), updated_at = ?3
                 WHERE id = ?1",
            )
            .bind(decision)
            .bind(effect)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(applied)
    }
}
