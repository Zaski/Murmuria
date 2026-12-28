//! The organisation as data: departments in four areas, each with its head and its specialties. The house's
//! departments (no project) belong to every project; a project may add its own. Whether a department works in a
//! project, or is convened for one request, is resolved from its default activation and the choices the owner and
//! Rumbo (the project's direction) recorded, the owner's always winning.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::db::{Sqlite, now_ms};
use crate::songs::Resolved as Song;
use crate::specialties::{CustomSpecialty, Kind, SpecialtyStore, State};

/// The areas, in the order the organisation shows them.
pub const AREAS: &[&str] = &["coordinate", "create", "care", "operate"];
/// How a department is switched on when nobody chose: `always` (locked on), `on_demand` (available, convened when
/// a request needs it), `per_project` (convened for every request while available), `exposed` (locked on in a
/// project that is published, per_project otherwise) and `scheduled` (convened when there is scheduled work).
pub const ACTIVATIONS: &[&str] = &["always", "on_demand", "per_project", "exposed", "scheduled"];

/// Longest name or head a project's own department may have.
const NAME_MAX: usize = 60;
/// Most specialties a project's own department may have.
const SPECIALTIES_MAX: usize = 30;
/// Longest key.
const KEY_MAX: usize = 40;

/// The id of a project's department of a key, as a SQL subquery: the project's own one first, else the house's.
/// `$key` and `$project` are SQL expressions (a column or a parameter).
macro_rules! project_department {
    ($key:literal, $project:literal) => {
        concat!(
            "(SELECT d.id FROM departments d WHERE d.key = ",
            $key,
            " AND (d.project_id IS NULL OR d.project_id = ",
            $project,
            ") ORDER BY d.project_id IS NULL LIMIT 1)"
        )
    };
}
pub(crate) use project_department;

/// The state of a house specialty; a custom one has its own (`specialties::State`).
pub const PERMANENT: &str = "permanent";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpecialtyView {
    pub key: String,
    /// English; the panel shows house specialties in the owner's language by key.
    pub name: String,
    /// `permanent` (the house's), `temporary` or `kept`.
    pub state: String,
    /// `starling` or `song`; a house specialty is a starling.
    pub kind: String,
    /// What a custom specialty does; empty for a house one.
    pub description: String,
    /// The decision where Silbo kept or dropped it (the owner can reverse it there).
    pub decision_id: Option<i64>,
    /// The piece that created it.
    pub task_id: Option<i64>,
}

impl SpecialtyView {
    pub fn permanent(key: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            state: PERMANENT.into(),
            kind: Kind::Starling.as_str().into(),
            description: String::new(),
            decision_id: None,
            task_id: None,
        }
    }

    fn custom(c: CustomSpecialty) -> Self {
        Self {
            key: c.key,
            name: c.name,
            state: c.state.as_str().into(),
            kind: c.kind.as_str().into(),
            description: c.description,
            decision_id: c.decision_id,
            task_id: Some(c.task_id),
        }
    }

    /// Whether a head may assign an order to it: the house's or a kept one, and a starling.
    fn assignable(&self) -> bool {
        (self.state == PERMANENT || self.state == State::Kept.as_str())
            && self.kind == Kind::Starling.as_str()
    }
}

/// The specialties a department's head may assign orders to.
pub fn assignable(d: &DepartmentView) -> Vec<&SpecialtyView> {
    d.specialties.iter().filter(|s| s.assignable()).collect()
}

/// The song-kind specialties of a department that were kept, which a head may give to an order like a song.
pub fn kept_songs(d: &DepartmentView) -> Vec<&SpecialtyView> {
    d.specialties
        .iter()
        .filter(|s| s.state == State::Kept.as_str() && s.kind == Kind::Song.as_str())
        .collect()
}

/// Where a department's state comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Locked on by its activation: nobody can switch it off.
    Fixed,
    Owner,
    Rumbo,
    Default,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DepartmentView {
    /// The row's id; not sent to the panel.
    #[serde(skip)]
    pub id: i64,
    pub key: String,
    pub area: String,
    pub position: i64,
    /// A project's own department (not the house's).
    pub custom: bool,
    /// English; the panel shows house departments in the owner's language by key.
    pub name: String,
    pub head: String,
    /// The head's portrait name, when it has one.
    pub portrait: Option<String>,
    /// A head whose name and art are not settled yet.
    pub provisional: bool,
    pub activation: String,
    pub specialties: Vec<SpecialtyView>,
    /// At request 0: available in the project. At request n: convened for request R-n.
    pub active: bool,
    pub locked: bool,
    pub source: Source,
    /// When the choice that decided it was made; none for a default or a fixed state.
    pub changed_at: Option<i64>,
    /// The owner's own choice at the asked scope, if any.
    pub owner: Option<bool>,
    /// Rumbo's own choice at the asked scope, if any.
    pub rumbo: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct NewSpecialty {
    pub name: String,
}

/// A project's own department.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct NewDepartment {
    pub name: String,
    pub head: String,
    /// One of AREAS; create when not said.
    #[serde(default)]
    pub area: Option<String>,
    #[serde(default)]
    pub specialties: Vec<NewSpecialty>,
}

/// Who records a choice. The HTTP API always records the owner; Rumbo writes from inside the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Owner,
    Rumbo,
}

impl By {
    pub fn as_str(self) -> &'static str {
        match self {
            By::Owner => "owner",
            By::Rumbo => "rumbo",
        }
    }
}

/// A recorded choice: on or off, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub active: bool,
    pub at: i64,
}

/// The choices recorded for one department in one project: for the whole project and for the asked request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Choices {
    pub project_owner: Option<Choice>,
    pub project_rumbo: Option<Choice>,
    pub request_owner: Option<Choice>,
    pub request_rumbo: Option<Choice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolved {
    pub active: bool,
    pub locked: bool,
    pub source: Source,
    pub changed_at: Option<i64>,
}

fn by(c: Choice, source: Source) -> Resolved {
    Resolved {
        active: c.active,
        locked: false,
        source,
        changed_at: Some(c.at),
    }
}

/// Whether a department is on. `request` 0 asks about the project (available or not); n asks whether it is
/// convened for request R-n. The owner's choice beats Rumbo's at either scope, and the owner switching a department
/// off for the project keeps Rumbo from convening it for a request.
pub fn resolve(activation: &str, exposed: bool, request: i64, c: &Choices) -> Resolved {
    if activation == "always" || (activation == "exposed" && exposed) {
        return Resolved {
            active: true,
            locked: true,
            source: Source::Fixed,
            changed_at: None,
        };
    }
    if request <= 0 {
        return match (c.project_owner, c.project_rumbo) {
            (Some(o), _) => by(o, Source::Owner),
            (None, Some(r)) => by(r, Source::Rumbo),
            (None, None) => Resolved {
                active: true,
                locked: false,
                source: Source::Default,
                changed_at: None,
            },
        };
    }
    if let Some(o) = c.request_owner {
        return by(o, Source::Owner);
    }
    if let Some(o) = c.project_owner.filter(|o| !o.active) {
        return by(o, Source::Owner);
    }
    if let Some(r) = c.request_rumbo {
        return by(r, Source::Rumbo);
    }
    if let Some(r) = c.project_rumbo.filter(|r| !r.active)
        && c.project_owner.is_none()
    {
        return by(r, Source::Rumbo);
    }
    Resolved {
        active: matches!(activation, "per_project" | "exposed"),
        locked: false,
        source: Source::Default,
        changed_at: None,
    }
}

/// The repository folder a `.git` entry points to: the folder itself, or the target of a `gitdir:` file (a
/// worktree or a submodule), relative paths read from where the file is.
fn git_dir(folder: &Path) -> Option<PathBuf> {
    let dotgit = folder.join(".git");
    if dotgit.is_dir() {
        return Some(dotgit);
    }
    let text = std::fs::read_to_string(&dotgit).ok()?;
    let target = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("gitdir:"))?
        .trim();
    let path = PathBuf::from(target);
    Some(if path.is_absolute() {
        path
    } else {
        folder.join(path)
    })
}

/// Whether a project folder is published: its Git configuration names a remote. Read from the files, with no git
/// process; a linked worktree's configuration is in the common folder its `commondir` names.
pub fn exposed(folder: Option<&Path>) -> bool {
    let Some(dir) = folder.and_then(git_dir) else {
        return false;
    };
    let common = std::fs::read_to_string(dir.join("commondir"))
        .ok()
        .map(|c| {
            let c = PathBuf::from(c.trim());
            if c.is_absolute() { c } else { dir.join(c) }
        })
        .unwrap_or(dir);
    std::fs::read_to_string(common.join("config"))
        .map(|config| {
            config
                .lines()
                .any(|l| l.trim_start().starts_with("[remote \""))
        })
        .unwrap_or(false)
}

/// A key for a name: lower-case ASCII letters, digits and `_`, accents folded, at most 40 characters.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars().flat_map(char::to_lowercase) {
        let c = match ch {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c if c.is_ascii_alphanumeric() => c,
            _ => '_',
        };
        if c == '_' && (out.is_empty() || out.ends_with('_')) {
            continue;
        }
        out.push(c);
    }
    out.truncate(KEY_MAX);
    let out = out.trim_end_matches('_').to_owned();
    if out.is_empty() { "custom".into() } else { out }
}

/// `base`, or `base_2`, `base_3`… : the first one `taken` does not hold, within the key length.
pub(crate) fn free_key(base: &str, taken: &[String]) -> String {
    if !taken.iter().any(|k| k == base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| {
            let suffix = format!("_{n}");
            let mut b = base.to_owned();
            b.truncate(KEY_MAX - suffix.len());
            format!("{}{suffix}", b.trim_end_matches('_'))
        })
        .find(|k| !taken.iter().any(|t| t == k))
        .unwrap_or_else(|| base.to_owned())
}

/// One line about a department for an agent's prompt, in English: its key, name, head and the specialties a head
/// may assign, then apart the names of its songs among `songs` (the project's pickable songs; none leaves them out).
pub fn prompt_line(d: &DepartmentView, songs: &[Song]) -> String {
    let specialties: Vec<&str> = assignable(d).iter().map(|s| s.name.as_str()).collect();
    let mut line = format!("{}: {}, head {}", d.key, d.name, d.head);
    if !specialties.is_empty() {
        line.push_str(&format!("; {}", specialties.join(", ")));
    }
    let songs: Vec<&str> = songs
        .iter()
        .filter(|s| s.department == d.key)
        .map(|s| s.name.as_str())
        .collect();
    if !songs.is_empty() {
        line.push_str(&format!("; songs: {}", songs.join(", ")));
    }
    line
}

#[derive(Debug)]
pub enum ActivationError {
    NotFound,
    Locked,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for ActivationError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(e)
    }
}

#[derive(Debug)]
pub enum AddError {
    /// The field that is not valid: name, head, area or specialties.
    Invalid(&'static str),
    /// The project already has a department of its own with that name.
    Exists,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for AddError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(e)
    }
}

#[derive(Debug)]
pub enum DeleteError {
    NotFound,
    /// The house's departments stay; a project can only switch them off.
    House,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for DeleteError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(e)
    }
}

pub trait DepartmentStore: Clone + Send + Sync + 'static {
    /// The house's departments and the project's own, by area and position, with their state at `request`
    /// (none or 0: the project).
    fn departments(
        &self,
        project: i64,
        request: Option<i64>,
    ) -> impl Future<Output = Result<Vec<DepartmentView>, sqlx::Error>> + Send;
    /// The house's departments as every project starts with them.
    fn house_departments(
        &self,
    ) -> impl Future<Output = Result<Vec<DepartmentView>, sqlx::Error>> + Send;
    /// Whether the project is published: a remote in its folder's Git configuration or an exposed repository.
    fn project_exposed(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<bool, sqlx::Error>> + Send;
    /// Record (or with None clear) one party's choice for a department in a project or one of its requests.
    fn set_activation(
        &self,
        project: i64,
        request: i64,
        key: &str,
        active: Option<bool>,
        by: By,
    ) -> impl Future<Output = Result<DepartmentView, ActivationError>> + Send;
    /// Whether the department works in the project; an unknown key is off.
    fn department_active(
        &self,
        project: i64,
        key: &str,
    ) -> impl Future<Output = Result<bool, sqlx::Error>> + Send;
    fn add_department(
        &self,
        project: i64,
        new: NewDepartment,
    ) -> impl Future<Output = Result<DepartmentView, AddError>> + Send;
    /// Remove one of the project's own departments; its tasks lose their department.
    fn delete_department(
        &self,
        project: i64,
        key: &str,
    ) -> impl Future<Output = Result<(), DeleteError>> + Send;
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    project_id: Option<i64>,
    key: String,
    area: String,
    position: i64,
    name: String,
    head: String,
    portrait: String,
    provisional: bool,
    activation: String,
}

const ROWS: &str =
    "SELECT id, project_id, key, area, position, name, head, portrait, provisional, activation
     FROM departments WHERE project_id IS NULL OR project_id = ?
     ORDER BY CASE area WHEN 'coordinate' THEN 0 WHEN 'create' THEN 1 WHEN 'care' THEN 2 ELSE 3 END,
              position, project_id IS NOT NULL, id";

impl Sqlite {
    /// The departments a project sees (none: the house's only), resolved at `request`.
    async fn load(
        &self,
        project: Option<i64>,
        request: i64,
    ) -> Result<Vec<DepartmentView>, sqlx::Error> {
        let pid = project.unwrap_or(0);
        let rows: Vec<Row> = sqlx::query_as(ROWS).bind(pid).fetch_all(&self.pool).await?;
        let specs: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT department_id, key, name FROM specialties
             WHERE department_id IN (SELECT id FROM departments WHERE project_id IS NULL OR project_id = ?)
             ORDER BY position, id",
        )
        .bind(pid)
        .fetch_all(&self.pool)
        .await?;
        let mut by_dept: HashMap<i64, Vec<SpecialtyView>> = HashMap::new();
        for (d, key, name) in specs {
            by_dept
                .entry(d)
                .or_default()
                .push(SpecialtyView::permanent(key, name));
        }
        if let Some(p) = project {
            for c in self.specialties_by_project(p).await? {
                by_dept
                    .entry(c.department_id)
                    .or_default()
                    .push(SpecialtyView::custom(c));
            }
        }
        let acts: Vec<(i64, i64, String, bool, i64)> = sqlx::query_as(
            "SELECT department_id, request, changed_by, active, changed_at FROM department_activations
             WHERE project_id = ? AND request IN (0, ?)",
        )
        .bind(pid)
        .bind(request.max(0))
        .fetch_all(&self.pool)
        .await?;
        let mut choices: HashMap<i64, Choices> = HashMap::new();
        for (d, req, who, active, at) in acts {
            let c = choices.entry(d).or_default();
            let choice = Some(Choice { active, at });
            match (req == 0, who.as_str()) {
                (true, "owner") => c.project_owner = choice,
                (true, _) => c.project_rumbo = choice,
                (false, "owner") => c.request_owner = choice,
                (false, _) => c.request_rumbo = choice,
            }
        }
        let exposed = match project {
            Some(p) => self.project_exposed(p).await?,
            None => false,
        };
        Ok(rows
            .into_iter()
            .map(|r| {
                let c = choices.get(&r.id).copied().unwrap_or_default();
                let s = resolve(&r.activation, exposed, request, &c);
                let (owner, rumbo) = if request > 0 {
                    (c.request_owner, c.request_rumbo)
                } else {
                    (c.project_owner, c.project_rumbo)
                };
                DepartmentView {
                    id: r.id,
                    specialties: by_dept.remove(&r.id).unwrap_or_default(),
                    key: r.key,
                    area: r.area,
                    position: r.position,
                    custom: r.project_id.is_some(),
                    name: r.name,
                    head: r.head,
                    portrait: (!r.portrait.is_empty()).then_some(r.portrait),
                    provisional: r.provisional,
                    activation: r.activation,
                    active: s.active,
                    locked: s.locked,
                    source: s.source,
                    changed_at: s.changed_at,
                    owner: owner.map(|c| c.active),
                    rumbo: rumbo.map(|c| c.active),
                }
            })
            .collect())
    }
}

fn valid_text(s: &str) -> bool {
    let n = s.trim().chars().count();
    (1..=NAME_MAX).contains(&n)
}

impl DepartmentStore for Sqlite {
    async fn departments(
        &self,
        project: i64,
        request: Option<i64>,
    ) -> Result<Vec<DepartmentView>, sqlx::Error> {
        self.load(Some(project), request.unwrap_or(0)).await
    }

    async fn house_departments(&self) -> Result<Vec<DepartmentView>, sqlx::Error> {
        self.load(None, 0).await
    }

    async fn project_exposed(&self, project: i64) -> Result<bool, sqlx::Error> {
        let row: Option<(Option<String>, bool)> = sqlx::query_as(
            "SELECT folder, EXISTS (SELECT 1 FROM repositories r WHERE r.project_id = p.id AND r.exposed = 1)
             FROM projects p WHERE p.id = ?",
        )
        .bind(project)
        .fetch_optional(&self.pool)
        .await?;
        let Some((folder, repo)) = row else {
            return Ok(false);
        };
        Ok(repo
            || folder
                .filter(|f| !f.trim().is_empty())
                .is_some_and(|f| exposed(Some(Path::new(&f)))))
    }

    async fn set_activation(
        &self,
        project: i64,
        request: i64,
        key: &str,
        active: Option<bool>,
        by: By,
    ) -> Result<DepartmentView, ActivationError> {
        let found = self
            .load(Some(project), request)
            .await?
            .into_iter()
            .find(|d| d.key == key)
            .ok_or(ActivationError::NotFound)?;
        if found.locked {
            return Err(ActivationError::Locked);
        }
        let id: i64 = sqlx::query_scalar(
            "SELECT id FROM departments WHERE key = ? AND (project_id IS NULL OR project_id = ?)",
        )
        .bind(key)
        .bind(project)
        .fetch_one(&self.pool)
        .await?;
        match active {
            Some(a) => {
                sqlx::query(
                    "INSERT INTO department_activations(project_id, request, department_id, changed_by, active, changed_at)
                     VALUES (?, ?, ?, ?, ?, ?)
                     ON CONFLICT(project_id, request, department_id, changed_by)
                     DO UPDATE SET active = excluded.active, changed_at = excluded.changed_at",
                )
                .bind(project)
                .bind(request.max(0))
                .bind(id)
                .bind(by.as_str())
                .bind(a)
                .bind(now_ms())
                .execute(&self.pool)
                .await?;
            }
            None => {
                sqlx::query(
                    "DELETE FROM department_activations
                     WHERE project_id = ? AND request = ? AND department_id = ? AND changed_by = ?",
                )
                .bind(project)
                .bind(request.max(0))
                .bind(id)
                .bind(by.as_str())
                .execute(&self.pool)
                .await?;
            }
        }
        self.load(Some(project), request)
            .await?
            .into_iter()
            .find(|d| d.key == key)
            .ok_or(ActivationError::NotFound)
    }

    async fn department_active(&self, project: i64, key: &str) -> Result<bool, sqlx::Error> {
        Ok(self
            .load(Some(project), 0)
            .await?
            .iter()
            .any(|d| d.key == key && d.active))
    }

    async fn add_department(
        &self,
        project: i64,
        new: NewDepartment,
    ) -> Result<DepartmentView, AddError> {
        let (name, head) = (new.name.trim(), new.head.trim());
        if !valid_text(name) {
            return Err(AddError::Invalid("name"));
        }
        if !valid_text(head) {
            return Err(AddError::Invalid("head"));
        }
        let area = new
            .area
            .as_deref()
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .unwrap_or("create");
        if !AREAS.contains(&area) {
            return Err(AddError::Invalid("area"));
        }
        if new.specialties.len() > SPECIALTIES_MAX
            || new.specialties.iter().any(|s| !valid_text(&s.name))
        {
            return Err(AddError::Invalid("specialties"));
        }
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let same: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM departments WHERE project_id = ? AND lower(trim(name)) = lower(?))",
        )
        .bind(project)
        .bind(name)
        .fetch_one(&mut *tx)
        .await?;
        if same {
            return Err(AddError::Exists);
        }
        let taken: Vec<String> = sqlx::query_scalar(
            "SELECT key FROM departments WHERE project_id IS NULL OR project_id = ?",
        )
        .bind(project)
        .fetch_all(&mut *tx)
        .await?;
        let key = free_key(&slug(name), &taken);
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO departments(project_id, key, area, position, name, head, portrait, provisional, activation,
                                     created_at)
             VALUES (?1, ?2, ?3,
                     (SELECT coalesce(max(position), 0) + 1 FROM departments
                      WHERE area = ?3 AND (project_id IS NULL OR project_id = ?1)),
                     ?4, ?5, '', 0, 'on_demand', ?6)
             RETURNING id",
        )
        .bind(project)
        .bind(&key)
        .bind(area)
        .bind(name)
        .bind(head)
        .bind(now_ms())
        .fetch_one(&mut *tx)
        .await?;
        let mut keys: Vec<String> = Vec::new();
        for (i, s) in new.specialties.iter().enumerate() {
            let k = free_key(&slug(&s.name), &keys);
            sqlx::query(
                "INSERT INTO specialties(department_id, key, name, position) VALUES (?, ?, ?, ?)",
            )
            .bind(id)
            .bind(&k)
            .bind(s.name.trim())
            .bind(i as i64 + 1)
            .execute(&mut *tx)
            .await?;
            keys.push(k);
        }
        tx.commit().await?;
        self.load(Some(project), 0)
            .await?
            .into_iter()
            .find(|d| d.key == key)
            .ok_or(AddError::Db(sqlx::Error::RowNotFound))
    }

    async fn delete_department(&self, project: i64, key: &str) -> Result<(), DeleteError> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let gone = sqlx::query("DELETE FROM departments WHERE project_id = ? AND key = ?")
            .bind(project)
            .bind(key)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if gone == 0 {
            let house: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM departments WHERE project_id IS NULL AND key = ?)",
            )
            .bind(key)
            .fetch_one(&mut *tx)
            .await?;
            return Err(if house {
                DeleteError::House
            } else {
                DeleteError::NotFound
            });
        }
        sqlx::query("UPDATE tasks SET department = '' WHERE project_id = ? AND department = ?")
            .bind(project)
            .bind(key)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::{store, temp_dir};
    use crate::db::{NewProject, ProjectStore};

    /// The organisation the company plan seeds: key, area, head, portrait, provisional, activation, specialties.
    const SEED: &[(&str, &str, &str, &str, bool, &str, usize)] = &[
        (
            "service",
            "coordinate",
            "Trina",
            "trina",
            false,
            "always",
            3,
        ),
        (
            "direction",
            "coordinate",
            "Rumbo",
            "rumbo",
            false,
            "always",
            3,
        ),
        ("product", "create", "Diana", "", true, "on_demand", 4),
        ("engineering", "create", "Bit", "bit", false, "on_demand", 7),
        ("uiux", "create", "Clic", "clic", false, "on_demand", 2),
        ("research", "create", "Lupe", "lupe", false, "on_demand", 4),
        ("art", "create", "Paleta", "paleta", false, "on_demand", 4),
        ("audiovisual", "create", "Toma", "", true, "on_demand", 3),
        (
            "gamedesign",
            "create",
            "Dado",
            "dado",
            false,
            "on_demand",
            3,
        ),
        ("content", "create", "Pluma", "pluma", false, "always", 3),
        ("docs", "create", "Folio", "folio", false, "per_project", 3),
        ("quality", "care", "Visto", "visto", false, "per_project", 3),
        ("security", "care", "Vigía", "vigia", false, "exposed", 4),
        (
            "improvement",
            "care",
            "Silbo",
            "silbo",
            false,
            "per_project",
            4,
        ),
        (
            "operations",
            "operate",
            "Tictac",
            "tictac",
            false,
            "scheduled",
            4,
        ),
        (
            "analytics",
            "operate",
            "Cifra",
            "cifra",
            false,
            "per_project",
            5,
        ),
    ];

    async fn project(db: &Sqlite, name: &str, folder: Option<String>) -> i64 {
        db.create_project(NewProject {
            name: name.into(),
            description: String::new(),
            folder,
        })
        .await
        .unwrap()
        .id
    }

    #[tokio::test]
    async fn the_seed_is_the_company_plans_organisation() {
        let (db, dir) = store("dept-seed").await;
        let all = db.house_departments().await.unwrap();
        assert_eq!(all.len(), 16);
        for (d, s) in all.iter().zip(SEED) {
            let portrait = (!s.3.is_empty()).then(|| s.3.to_owned());
            assert_eq!(
                (
                    d.key.as_str(),
                    d.area.as_str(),
                    d.head.as_str(),
                    &d.portrait,
                    d.provisional,
                    d.activation.as_str(),
                    d.specialties.len()
                ),
                (s.0, s.1, s.2, &portrait, s.4, s.5, s.6),
                "{}",
                s.0
            );
            assert!(!d.custom && d.active, "{}", d.key);
            assert_eq!(d.locked, d.activation == "always", "{}", d.key);
        }
        let per_area: Vec<usize> = AREAS
            .iter()
            .map(|a| all.iter().filter(|d| d.area == *a).count())
            .collect();
        assert_eq!(per_area, [2, 9, 3, 2]);
        let specs: Vec<(&str, &SpecialtyView)> = all
            .iter()
            .flat_map(|d| d.specialties.iter().map(move |s| (d.key.as_str(), s)))
            .collect();
        // The songs that were specialties live in the songs library now.
        assert_eq!(specs.len(), 59);
        let eng: Vec<&str> = all[3].specialties.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(
            eng,
            [
                "architecture",
                "networking",
                "frontend",
                "backend",
                "data",
                "implementation",
                "optimisation"
            ]
        );
        assert_eq!(
            (all[6].name.as_str(), prompt_line(&all[6], &[])),
            (
                "Visual art",
                "art: Visual art, head Paleta; Illustration, Iconography, Brand and corporate image, 3D".into()
            )
        );
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn the_heads_line_names_its_departments_pickable_songs_apart() {
        use crate::songs::{At, SongStore};
        let (db, dir) = store("dept-line-songs").await;
        let p = project(&db, "P", None).await;
        db.veto_song(At::Project(p), "engineering.tests_first", true)
            .await
            .unwrap();
        let all = db.departments(p, None).await.unwrap();
        let songs = db.head_songs(p).await.unwrap();
        let eng = all.iter().find(|d| d.key == "engineering").unwrap();
        assert_eq!(
            prompt_line(eng, &songs),
            "engineering: Engineering, head Bit; Architecture and systems (classes, services and how they talk), \
             Communications and networks (APIs, protocols, internet, real time), Frontend, Backend, Data, \
             Implementation (write and test the code), Optimisation (fast and frugal); songs: Optimisation (fast \
             and frugal), Clean code (patterns, standards, maintainable)"
        );
        // A department with no songs of its own among them lists none.
        let mut bare = eng.clone();
        bare.key = "legal".into();
        assert!(!prompt_line(&bare, &songs).contains("songs:"));
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    fn c(active: bool, at: i64) -> Option<Choice> {
        Some(Choice { active, at })
    }

    #[test]
    fn activation_resolves_with_the_owner_winning() {
        let none = Choices::default();
        let r = |act: &str, exp: bool, req: i64, ch: Choices| {
            let x = resolve(act, exp, req, &ch);
            (x.active, x.locked, x.source)
        };
        // Locked: always, and exposed on a published project, whatever anyone chose.
        let off_by_owner = Choices {
            project_owner: c(false, 1),
            request_owner: c(false, 2),
            ..none
        };
        assert_eq!(
            r("always", false, 0, off_by_owner),
            (true, true, Source::Fixed)
        );
        assert_eq!(
            r("exposed", true, 3, off_by_owner),
            (true, true, Source::Fixed)
        );
        assert_eq!(
            r("exposed", false, 0, off_by_owner),
            (false, false, Source::Owner)
        );
        // Project scope: owner beats Rumbo; nobody chose, available.
        let both = Choices {
            project_owner: c(true, 1),
            project_rumbo: c(false, 2),
            ..none
        };
        assert_eq!(r("on_demand", false, 0, both), (true, false, Source::Owner));
        let rumbo_only = Choices {
            project_rumbo: c(false, 2),
            ..none
        };
        assert_eq!(
            r("on_demand", false, 0, rumbo_only),
            (false, false, Source::Rumbo)
        );
        assert_eq!(
            r("on_demand", false, 0, none),
            (true, false, Source::Default)
        );
        // Request scope: owner beats Rumbo.
        let req = Choices {
            request_owner: c(false, 3),
            request_rumbo: c(true, 4),
            ..none
        };
        assert_eq!(
            r("per_project", false, 1, req),
            (false, false, Source::Owner)
        );
        // The owner's project off beats Rumbo convening it for a request.
        let owner_off = Choices {
            project_owner: c(false, 1),
            request_rumbo: c(true, 4),
            ..none
        };
        let x = resolve("on_demand", false, 1, &owner_off);
        assert_eq!(
            (x.active, x.source, x.changed_at),
            (false, Source::Owner, Some(1))
        );
        // The owner's project on keeps Rumbo's project off from applying; Rumbo's request choice still counts.
        let owner_on = Choices {
            project_owner: c(true, 1),
            project_rumbo: c(false, 2),
            ..none
        };
        assert_eq!(
            r("per_project", false, 1, owner_on),
            (true, false, Source::Default)
        );
        // Rumbo's project off holds a request back until Rumbo convenes it for that request.
        assert_eq!(
            r("per_project", false, 1, rumbo_only),
            (false, false, Source::Rumbo)
        );
        let rumbo_convenes = Choices {
            project_rumbo: c(false, 2),
            request_rumbo: c(true, 5),
            ..none
        };
        assert_eq!(
            r("per_project", false, 1, rumbo_convenes),
            (true, false, Source::Rumbo)
        );
        // Clearing the owner's row gives the decision back to Rumbo's.
        let cleared = Choices {
            request_owner: None,
            ..req
        };
        assert_eq!(
            r("per_project", false, 1, cleared),
            (true, false, Source::Rumbo)
        );
        // Defaults per activation kind for a request.
        for (kind, convened) in [
            ("per_project", true),
            ("exposed", true),
            ("on_demand", false),
            ("scheduled", false),
        ] {
            assert_eq!(
                r(kind, false, 2, none),
                (convened, false, Source::Default),
                "{kind}"
            );
        }
    }

    #[test]
    fn a_folder_is_exposed_when_its_git_config_has_a_remote() {
        let dir = temp_dir("dept-exposed");
        assert!(!exposed(None));
        assert!(!exposed(Some(&dir)), "no repository");
        let main = dir.join("main");
        std::fs::create_dir_all(main.join(".git")).unwrap();
        std::fs::write(
            main.join(".git/config"),
            "[core]\n\tbare = false\n[branch \"main\"]\n\tremote = origin\n",
        )
        .unwrap();
        assert!(!exposed(Some(&main)), "a branch line is no remote");
        std::fs::write(
            main.join(".git/config"),
            "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = https://example.com/r.git\n",
        )
        .unwrap();
        assert!(exposed(Some(&main)));
        // A linked worktree: `.git` is a file pointing to its folder, whose commondir is the main repository.
        let wt = dir.join("wt");
        let wt_git = main.join(".git/worktrees/wt");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::create_dir_all(&wt_git).unwrap();
        std::fs::write(wt_git.join("commondir"), "../..\n").unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", wt_git.display())).unwrap();
        assert!(exposed(Some(&wt)));
        // A relative gitdir with no remote anywhere.
        let local = dir.join("local");
        std::fs::create_dir_all(local.join("repo")).unwrap();
        std::fs::write(local.join("repo/config"), "[core]\n").unwrap();
        std::fs::write(local.join(".git"), "gitdir: repo\n").unwrap();
        assert!(!exposed(Some(&local)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn slugs_fold_accents_and_symbols() {
        assert_eq!(slug("Legal"), "legal");
        assert_eq!(slug("  Ventas y Atención  "), "ventas_y_atencion");
        assert_eq!(slug("Diseño & Señal!"), "diseno_senal");
        assert_eq!(slug("Ünïcôdé Çà"), "unicode_ca");
        assert_eq!(slug("¿?"), "custom");
        assert_eq!(slug(""), "custom");
        assert_eq!(slug(&"x".repeat(50)).len(), 40);
        assert_eq!(free_key("art", &["art".into(), "art_2".into()]), "art_3");
    }

    #[tokio::test]
    async fn choices_are_recorded_with_who_and_when_and_locked_ones_refuse() {
        let (db, dir) = store("dept-set").await;
        let p = project(&db, "P", None).await;
        let v = db
            .set_activation(p, 0, "quality", Some(false), By::Rumbo)
            .await
            .unwrap();
        assert_eq!(
            (v.active, v.source, v.rumbo, v.owner),
            (false, Source::Rumbo, Some(false), None)
        );
        assert!(v.changed_at.is_some_and(|t| t > 0));
        let v = db
            .set_activation(p, 0, "quality", Some(true), By::Owner)
            .await
            .unwrap();
        assert_eq!(
            (v.active, v.source, v.owner, v.rumbo),
            (true, Source::Owner, Some(true), Some(false))
        );
        let rows: Vec<(String, bool)> = sqlx::query_as(
            "SELECT changed_by, active FROM department_activations WHERE project_id = ? ORDER BY changed_by",
        )
        .bind(p)
        .fetch_all(&db.pool)
        .await
        .unwrap();
        assert_eq!(rows, [("owner".into(), true), ("rumbo".into(), false)]);
        // Clearing the owner's choice hands it back to Rumbo's.
        let v = db
            .set_activation(p, 0, "quality", None, By::Owner)
            .await
            .unwrap();
        assert_eq!((v.active, v.source, v.owner), (false, Source::Rumbo, None));
        assert!(!db.department_active(p, "quality").await.unwrap());
        assert!(db.department_active(p, "product").await.unwrap());
        assert!(!db.department_active(p, "nobody").await.unwrap());
        // Per request: convened for R-2 only.
        let v = db
            .set_activation(p, 2, "art", Some(true), By::Rumbo)
            .await
            .unwrap();
        assert_eq!((v.active, v.source), (true, Source::Rumbo));
        let r2 = db.departments(p, Some(2)).await.unwrap();
        let r3 = db.departments(p, Some(3)).await.unwrap();
        let art = |all: &[DepartmentView]| all.iter().find(|d| d.key == "art").unwrap().active;
        assert!(art(&r2) && !art(&r3));
        // Locked and unknown departments refuse.
        assert!(matches!(
            db.set_activation(p, 0, "service", Some(false), By::Owner)
                .await,
            Err(ActivationError::Locked)
        ));
        assert!(matches!(
            db.set_activation(p, 0, "legal", Some(false), By::Owner)
                .await,
            Err(ActivationError::NotFound)
        ));
        // Another project's own department is not this one's.
        let q = project(&db, "Q", None).await;
        db.add_department(
            q,
            NewDepartment {
                name: "Legal".into(),
                head: "Ley".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(matches!(
            db.set_activation(p, 0, "legal", Some(false), By::Owner)
                .await,
            Err(ActivationError::NotFound)
        ));
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn security_is_locked_on_an_exposed_project() {
        let (db, dir) = store("dept-exposed-store").await;
        let folder = dir.join("site");
        std::fs::create_dir_all(folder.join(".git")).unwrap();
        std::fs::write(folder.join(".git/config"), "[remote \"origin\"]\n").unwrap();
        let p = project(&db, "Site", Some(folder.to_string_lossy().to_string())).await;
        let local = project(&db, "Local", None).await;
        assert!(db.project_exposed(p).await.unwrap());
        assert!(!db.project_exposed(local).await.unwrap());
        let sec = |all: Vec<DepartmentView>| all.into_iter().find(|d| d.key == "security").unwrap();
        assert!(sec(db.departments(p, None).await.unwrap()).locked);
        assert!(matches!(
            db.set_activation(p, 0, "security", Some(false), By::Owner)
                .await,
            Err(ActivationError::Locked)
        ));
        let v = db
            .set_activation(local, 0, "security", Some(false), By::Owner)
            .await
            .unwrap();
        assert!(!v.active && !v.locked);
        // A repository marked exposed publishes the project too.
        sqlx::query(
            "INSERT INTO repositories(project_id, provider, account, remote) VALUES (?, 'github', 'a', 'r')",
        )
        .bind(local)
        .execute(&db.pool)
        .await
        .unwrap();
        assert!(sec(db.departments(local, None).await.unwrap()).locked);
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn projects_add_and_remove_departments_of_their_own() {
        let (db, dir) = store("dept-custom").await;
        let p = project(&db, "P", None).await;
        let legal = db
            .add_department(
                p,
                NewDepartment {
                    name: " Legal ".into(),
                    head: "Ley".into(),
                    area: Some("care".into()),
                    specialties: ["Contratos", "Litigios", "Contratos!"]
                        .map(|name| NewSpecialty { name: name.into() })
                        .to_vec(),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            (
                legal.key.as_str(),
                legal.area.as_str(),
                legal.custom,
                legal.portrait.clone(),
                legal.activation.as_str(),
                legal.active,
                legal.position
            ),
            ("legal", "care", true, None, "on_demand", true, 4)
        );
        let specs: Vec<&str> = legal.specialties.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(specs, ["contratos", "litigios", "contratos_2"]);
        // Listed after the house's in its area.
        let all = db.departments(p, None).await.unwrap();
        let care: Vec<&str> = all
            .iter()
            .filter(|d| d.area == "care")
            .map(|d| d.key.as_str())
            .collect();
        assert_eq!(care, ["quality", "security", "improvement", "legal"]);
        // A name that slugs to a house key gets a suffix; the same name twice is refused.
        let art = db
            .add_department(
                p,
                NewDepartment {
                    name: "Art".into(),
                    head: "Óleo".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!((art.key.as_str(), art.area.as_str()), ("art_2", "create"));
        assert!(matches!(
            db.add_department(
                p,
                NewDepartment {
                    name: "legal".into(),
                    head: "Otra".into(),
                    ..Default::default()
                }
            )
            .await,
            Err(AddError::Exists)
        ));
        for (bad, field) in [
            (
                NewDepartment {
                    name: " ".into(),
                    head: "H".into(),
                    ..Default::default()
                },
                "name",
            ),
            (
                NewDepartment {
                    name: "N".into(),
                    head: "x".repeat(61),
                    ..Default::default()
                },
                "head",
            ),
            (
                NewDepartment {
                    name: "N".into(),
                    head: "H".into(),
                    area: Some("sales".into()),
                    ..Default::default()
                },
                "area",
            ),
            (
                NewDepartment {
                    name: "N".into(),
                    head: "H".into(),
                    specialties: vec![NewSpecialty {
                        name: "x".repeat(61),
                    }],
                    ..Default::default()
                },
                "specialties",
            ),
        ] {
            match db.add_department(p, bad).await {
                Err(AddError::Invalid(f)) => assert_eq!(f, field),
                other => panic!("{field}: {other:?}"),
            }
        }
        // Deleting: the house's stay, the project's own go and its tasks lose the key.
        let now = now_ms();
        sqlx::query(
            "INSERT INTO tasks(project_id, title, department, created_at, updated_at, state_changed_at)
             VALUES (?1, 'a', 'legal', ?2, ?2, ?2), (?1, 'b', 'art', ?2, ?2, ?2)",
        )
        .bind(p)
        .bind(now)
        .execute(&db.pool)
        .await
        .unwrap();
        assert!(matches!(
            db.delete_department(p, "art").await,
            Err(DeleteError::House)
        ));
        assert!(matches!(
            db.delete_department(p, "nobody").await,
            Err(DeleteError::NotFound)
        ));
        db.delete_department(p, "legal").await.unwrap();
        let depts: Vec<String> =
            sqlx::query_scalar("SELECT department FROM tasks WHERE project_id = ? ORDER BY id")
                .bind(p)
                .fetch_all(&db.pool)
                .await
                .unwrap();
        assert_eq!(depts, ["", "art"]);
        assert!(
            db.departments(p, None)
                .await
                .unwrap()
                .iter()
                .all(|d| d.key != "legal")
        );
        // Deleting the project takes its own departments, their specialties and its choices with it.
        db.set_activation(p, 0, "art_2", Some(false), By::Owner)
            .await
            .unwrap();
        db.set_activation(p, 0, "art", Some(false), By::Owner)
            .await
            .unwrap();
        sqlx::query("DELETE FROM projects WHERE id = ?")
            .bind(p)
            .execute(&db.pool)
            .await
            .unwrap();
        let left: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM departments), (SELECT count(*) FROM specialties),
                    (SELECT count(*) FROM department_activations)",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(left, (16, 59, 0));
        db.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
