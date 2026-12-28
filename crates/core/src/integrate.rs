//! Integration: what happens to a task after it passes review (record 0002). Its commit is rebased onto the project's
//! base branch, a starling with write tools resolves any conflict inside the task's worktree, the migrations it adds
//! are renumbered after the base branch's, the project's checks run, Vigía looks at what would be published, and
//! only then the base branch moves onto the commit, as a fast-forward of exactly one commit, and is pushed when the
//! project allows it. The task's worktree and branch go afterwards, locally and on the remote.
//!
//! The base branch is never moved with a force: either a fast-forward merge in the folder that has it checked out
//! (so the owner's own changes there are never lost), or a compare-and-swap of the ref when nobody has it checked
//! out. Anything that stops leaves the base branch as it was.
//!
//! Around it: the scheduler holds back tasks that touch what an unintegrated branch touches (`held`), a cancelled
//! task's unfinished work is kept on a `kept/` branch with a question for the owner (`leftovers`), and a sweep
//! deletes every branch whose work is already in the base branch and never one that still holds work (`sweep`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use serde_json::json;

use crate::api::{AppState, Store};
use crate::claude::CallError;
use crate::db::{Project, now_ms};
use crate::detect;
use crate::pipeline::{
    self, Ending, Launch, PipelineStore, ResolveInput, Stop, TaskPatch, git, patch, stage,
};
use crate::settings::Effective;
use crate::work::{KEPT_ASKER, KEPT_EFFECTS, NewDecision, NewOption, Task};

/// How many times the integrator is asked to resolve one rebase before the task stops.
pub const MAX_RESOLVES: usize = 2;

/// Times the integrator may mend a task whose checks fail on the base branch before the task stops.
pub const MAX_MENDS: usize = 2;

/// How a retry of the integrator opens: it left conflicts behind.
pub const RETRY_UNRESOLVED: &str = "Previous attempt left conflicts unresolved";

// ---- Pure helpers ---------------------------------------------------------------------------------------------

/// A migration file name as `<digits>_<name>.sql`: its number, how many digits it is written with, and the rest.
fn migration(name: &str) -> Option<(u64, usize, &str)> {
    let stem = name.strip_suffix(".sql")?;
    let (digits, rest) = stem.split_once('_')?;
    if digits.is_empty() || rest.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((digits.parse().ok()?, digits.len(), rest))
}

/// The renames that put the migrations a task adds after the ones the base branch has, for one `migrations` folder:
/// `main` are the names the base branch has there, `added` the names the task adds. A migration whose number is at
/// or below the base branch's highest, or that repeats another, moves to the next numbers (`max + 1`, `max + 2`…),
/// in their order, keeping the digits' width; the files after it keep their order too. Names that are not
/// `<digits>_<name>.sql` are left out. Returns `(old name, new name)` for the files that move.
pub fn renumber(main: &[&str], added: &[&str]) -> Vec<(String, String)> {
    let mut floor = main
        .iter()
        .filter_map(|n| migration(n).map(|m| m.0))
        .max()
        .unwrap_or(0);
    let mut files: Vec<(u64, usize, &str, &str)> = added
        .iter()
        .filter_map(|n| migration(n).map(|(num, width, rest)| (num, width, rest, *n)))
        .collect();
    files.sort_by(|a, b| (a.0, a.3).cmp(&(b.0, b.3)));
    let mut moves = Vec::new();
    for (num, width, rest, name) in files {
        if num > floor {
            floor = num;
        } else {
            floor += 1;
            moves.push((name.to_owned(), format!("{floor:0width$}_{rest}.sql")));
        }
    }
    moves
}

fn normal_path(p: &str) -> String {
    p.trim().replace('\\', "/").trim_matches('/').to_owned()
}

/// Whether two sets of paths touch the same parts of the project: one is a path prefix (by whole components) of the
/// other. A list that is empty is not known yet, so it overlaps everything.
pub fn overlaps(a: &[String], b: &[String]) -> bool {
    if a.is_empty() || b.is_empty() {
        return true;
    }
    let covers = |long: &str, short: &str| {
        short.is_empty() || long == short || long.starts_with(&format!("{short}/"))
    };
    let (a, b): (Vec<String>, Vec<String>) = (
        a.iter().map(|p| normal_path(p)).collect(),
        b.iter().map(|p| normal_path(p)).collect(),
    );
    a.iter()
        .any(|x| b.iter().any(|y| covers(x, y) || covers(y, x)))
}

/// Whether the work of a branch is in the base branch, from the output of `git cherry <base> <branch>`: no line, or
/// only `-` lines (each commit has an equivalent there). A `+` line is work that is not.
pub fn in_main(cherry: &str) -> bool {
    cherry
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .all(|l| l.starts_with('-'))
}

/// The signature lines of a commit message, in any case: a `Co-authored-by` trailer, and the tool signature
/// `Generated with ...` (a line that starts with it, after an optional emoji or bullet, or that carries a link, as
/// the trailer of a coding tool does). Plain prose that happens to say "generated with" is not a signature. The
/// owner is the only signature of a commit.
pub fn veto_lines(message: &str) -> Vec<String> {
    message
        .lines()
        .map(str::trim)
        .filter(|l| {
            let lower = l.to_lowercase();
            let lead = lower.trim_start_matches(|c: char| !c.is_alphanumeric());
            lower.starts_with("co-authored-by:")
                || lead.starts_with("generated with")
                || (lower.contains("generated with")
                    && (lower.contains("](")
                        || lower.contains("http://")
                        || lower.contains("https://")))
        })
        .map(str::to_owned)
        .collect()
}

/// Whether a text still has the markers of a conflict: a line that opens one and a line that closes one.
pub fn conflict_markers(text: &str) -> bool {
    let opens = text.lines().any(|l| l.starts_with("<<<<<<<"));
    let closes = text.lines().any(|l| l.starts_with(">>>>>>>"));
    opens && closes
}

/// `text` with the file name `old` replaced by `new` wherever it stands alone (not inside a longer name).
pub fn replace_name(text: &str, old: &str, new: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(old) {
        let before = rest[..at]
            .chars()
            .next_back()
            .or_else(|| out.chars().next_back());
        out.push_str(&rest[..at]);
        if before.is_some_and(word) {
            out.push_str(old);
        } else {
            out.push_str(new);
        }
        rest = &rest[at + old.len()..];
    }
    out.push_str(rest);
    out
}

/// The folder that has `branch` checked out, from `git worktree list --porcelain`.
pub fn checked_out(listing: &str, branch: &str) -> Option<PathBuf> {
    let want = format!("refs/heads/{branch}");
    let mut path: Option<&str> = None;
    for line in listing.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            path = Some(p.trim());
        } else if line.strip_prefix("branch ").map(str::trim) == Some(want.as_str()) {
            return path.map(PathBuf::from);
        } else if line.trim().is_empty() {
            path = None;
        }
    }
    None
}

/// `kept/<id>-<slug>` for a task's branch `task/<id>-<slug>`.
pub fn kept_name(branch: &str) -> String {
    format!("kept/{}", branch.strip_prefix("task/").unwrap_or(branch))
}

// ---- Settings -------------------------------------------------------------------------------------------------

/// The project's integration settings.
#[derive(Debug, Clone)]
pub struct Config {
    pub enabled: bool,
    pub base: String,
    pub push: bool,
    pub remote: String,
    pub checks: Vec<crate::checks::Check>,
    pub licences: Vec<String>,
    pub vetoes: Vec<crate::vigia::Veto>,
    pub model: String,
    pub effort: String,
}

impl Config {
    pub fn of(eff: &[Effective]) -> Self {
        let get = |k: &str| pipeline::setting(eff, k);
        let text = |k: &str, d: &str| get(k).as_str().unwrap_or(d).to_owned();
        Self {
            enabled: get("integration.enabled").as_bool().unwrap_or(true),
            base: text("integration.base", "main"),
            push: get("integration.push").as_bool().unwrap_or(false),
            remote: text("integration.remote", "origin"),
            checks: crate::checks::parse(&get("integration.checks")),
            licences: get("vigia.licences")
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            vetoes: crate::vigia::vetoes(&get("vigia.vetoes")),
            model: text("integrator.model", "opus"),
            effort: crate::settings::effort_flag(&get("integrator.effort")),
        }
    }
}

/// The project's settings, global and its own.
pub async fn config_of<S: Store>(st: &AppState<S>, project: i64) -> Config {
    let global = st.store.settings(None).await.unwrap_or_default();
    let local = st.store.settings(Some(project)).await.unwrap_or_default();
    Config::of(&crate::settings::effective(&global, &local))
}

// ---- The repository lock --------------------------------------------------------------------------------------

static LOCKS: LazyLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
    LazyLock::new(Mutex::default);

/// The lock of a repository: moving the base branch, pushing, sweeping and keeping leftovers take it one at a time.
pub fn repo_lock(folder: &Path) -> Arc<tokio::sync::Mutex<()>> {
    let key = std::fs::canonicalize(folder)
        .unwrap_or_else(|_| folder.to_path_buf())
        .to_string_lossy()
        .to_lowercase();
    LOCKS
        .lock()
        .map(|mut all| all.entry(key).or_default().clone())
        .unwrap_or_default()
}

// ---- Git helpers ----------------------------------------------------------------------------------------------

async fn rev(dir: &Path, what: &str) -> Result<String, String> {
    git(
        dir,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{what}^{{commit}}"),
        ],
    )
    .await
}

/// Whether the project's base branch exists.
pub async fn base_exists(folder: &Path, base: &str) -> bool {
    rev(folder, &format!("refs/heads/{base}"))
        .await
        .is_ok_and(|s| !s.is_empty())
}

async fn branch_exists(folder: &Path, branch: &str) -> bool {
    rev(folder, &format!("refs/heads/{branch}"))
        .await
        .is_ok_and(|s| !s.is_empty())
}

/// Whether the branch's work is in `base`, by `git cherry`. A branch that cannot be read is never in main.
async fn branch_in_main(folder: &Path, base: &str, branch: &str) -> bool {
    match git(folder, &["cherry", base, branch]).await {
        Ok(out) => in_main(&out),
        Err(_) => false,
    }
}

/// Where a task's own work begins in its branch: the commit its worktree started from when that is still behind
/// HEAD, otherwise the point where the branch left the base branch. A branch moved onto a newer base branch since
/// then begins at that newer point, so what the base branch already had is never taken for the task's own.
async fn own_base(cwd: &Path, task: &Task, base_ref: &str) -> Option<String> {
    let left = git(cwd, &["merge-base", "HEAD", base_ref])
        .await
        .ok()
        .filter(|s| !s.is_empty());
    let behind = async |older: &str, newer: &str| {
        git(cwd, &["merge-base", "--is-ancestor", older, newer])
            .await
            .is_ok()
    };
    if task.base_sha.is_empty() || !behind(&task.base_sha, "HEAD").await {
        return left;
    }
    if let Some(left) = left
        && left != task.base_sha
        && behind(&task.base_sha, &left).await
        // A branch wholly in the base branch keeps its start: its work is there, not missing.
        && rev(cwd, "HEAD").await.is_ok_and(|head| head != left)
    {
        return Some(left);
    }
    Some(task.base_sha.clone())
}

/// Whether the task's branch has commits of its own, not yet moved onto the base branch.
pub async fn has_own_commits(cwd: &Path, folder: &Path, task: &Task, base: &str) -> bool {
    if !base_exists(folder, base).await {
        return false;
    }
    let Some(from) = own_base(cwd, task, &format!("refs/heads/{base}")).await else {
        return false;
    };
    git(cwd, &["rev-list", "--count", &format!("{from}..HEAD")])
        .await
        .ok()
        .and_then(|n| n.parse::<u64>().ok())
        .is_some_and(|n| n > 0)
}

/// The paths the task's branch changes, as a JSON list (the scheduler compares them with other tasks').
pub async fn touched(cwd: &Path, task: &Task, base: &str) -> String {
    let from = own_base(cwd, task, &format!("refs/heads/{base}")).await;
    let paths = match from {
        Some(from) => git(cwd, &["diff", "--name-only", "-z", &from, "HEAD"])
            .await
            .unwrap_or_default(),
        None => String::new(),
    };
    let list: Vec<&str> = paths.split('\0').filter(|p| !p.is_empty()).collect();
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".into())
}

/// The paths the finished piece's branch changes, as a JSON list, when it has work to move onto the base branch; None
/// when Integration is off or there is nothing to move. With its worktree gone the paths are unknown: an empty list,
/// which holds back everything.
pub async fn to_integrate<S: Store>(st: &AppState<S>, piece: i64) -> Option<String> {
    let task = st.store.task(piece).await.ok().flatten()?;
    let p = st.store.project(task.project_id).await.ok().flatten()?;
    let folder = PathBuf::from(p.folder.clone().filter(|f| !f.trim().is_empty())?);
    if task.branch.is_empty() || !pipeline::is_repo(&folder).await {
        return None;
    }
    let cfg = config_of(st, p.id).await;
    if !cfg.enabled
        || !base_exists(&folder, &cfg.base).await
        || in_main_branch(&folder, &cfg.base, &task.branch).await
    {
        return None;
    }
    let wt = st
        .pipeline
        .worktrees
        .join(format!("p{}", p.id))
        .join(format!("t{}", task.id));
    Some(if wt.join(".git").exists() {
        touched(&wt, &task, &cfg.base).await
    } else {
        "[]".into()
    })
}

/// The department whose lessons the integrator reads: the piece's.
fn department(task: &Task) -> &str {
    match task.department.trim() {
        "" => crate::orders::DEFAULT_DEPARTMENT,
        d => d,
    }
}

/// Whether an agent of the task, or of one of its work orders, is still running (perhaps being stopped).
pub async fn busy<S: Store>(st: &AppState<S>, task_id: i64) -> bool {
    let project = match st.store.task(task_id).await {
        Ok(Some(t)) => t.project_id,
        _ => return false,
    };
    let mut ids = vec![task_id];
    ids.extend(
        st.store
            .tasks(project)
            .await
            .unwrap_or_default()
            .iter()
            .filter(|t| t.parent_id == Some(task_id))
            .map(|t| t.id),
    );
    st.pipeline
        .running
        .lock()
        .map(|r| ids.iter().any(|id| r.contains_key(id)))
        .unwrap_or(true)
}

/// What the builder said when it committed: the last `committed` event of the task, else its title.
pub async fn committed_summary<S: Store>(st: &AppState<S>, task: &Task) -> String {
    st.store
        .task_events(task.id)
        .await
        .unwrap_or_default()
        .into_iter()
        .rev()
        .find(|e| e.kind == "committed")
        .map(|e| e.note)
        .unwrap_or_else(|| task.title.clone())
}

/// The files Git could not merge in `cwd`.
pub(crate) async fn unmerged(cwd: &Path) -> Vec<String> {
    git(cwd, &["diff", "--name-only", "--diff-filter=U", "-z"])
        .await
        .unwrap_or_default()
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}

async fn rebasing(cwd: &Path) -> bool {
    for name in ["rebase-merge", "rebase-apply"] {
        if let Ok(p) = git(cwd, &["rev-parse", "--git-path", name]).await
            && cwd.join(p.trim()).exists()
        {
            return true;
        }
    }
    false
}

/// Whether a worktree holds no change at all; false when Git cannot say.
async fn nothing_changed(cwd: &Path) -> bool {
    git(cwd, &["status", "--porcelain"])
        .await
        .is_ok_and(|s| s.trim().is_empty())
}

/// A rebase left halfway is aborted: the branch goes back to where it was.
async fn abort_rebase(cwd: &Path) {
    if rebasing(cwd).await {
        let _ = git(cwd, &["rebase", "--abort"]).await;
    }
}

/// Commit (or amend) in `cwd` with `msg` from a file, so nothing in the message is read as an option.
async fn commit_with(cwd: &Path, msg: &str, amend: bool) -> Result<(), String> {
    let file = cwd.join(".git-murmuria-msg");
    std::fs::write(&file, msg).map_err(|e| e.to_string())?;
    let f = file.to_string_lossy().to_string();
    let r = if amend {
        git(cwd, &["commit", "-q", "--amend", "-F", &f]).await
    } else {
        git(cwd, &["commit", "-q", "-F", &f]).await
    };
    let _ = std::fs::remove_file(&file);
    r.map(|_| ())
}

fn first_lines(text: &str, n: usize) -> String {
    text.lines().take(n).collect::<Vec<_>>().join("\n")
}

fn conflict(why: impl Into<String>) -> Stop {
    Stop::Unintegrated("conflict", why.into())
}

// ---- Integration ----------------------------------------------------------------------------------------------

/// A task's commit now on the base branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Integrated {
    /// The commit on the base branch.
    pub sha: String,
    /// Whether the base branch was pushed.
    pub pushed: bool,
}

impl Integrated {
    /// The commit's short name.
    pub fn short(&self) -> String {
        self.sha.chars().take(7).collect()
    }
}

/// How one pass of the flow ended: the base branch moved under it (the pass is repeated), or it is done.
enum Pass {
    Moved,
    Done(Integrated),
}

async fn event<S: Store>(st: &AppState<S>, task: i64, note: impl AsRef<str>) {
    let note: String = note.as_ref().chars().take(600).collect();
    let _ = st.store.add_task_event(task, "integration", &note).await;
}

/// Move a reviewed, committed task onto the project's base branch. `cwd` is the task's worktree, `folder` the
/// project's. Ok(None) when there is nothing to integrate (no branch, no base branch, no commits of its own): the
/// task finishes as it did before Integration. Anything that stops it leaves the base branch as it was and the
/// task's worktree on its own branch, never halfway through a rebase.
pub(crate) async fn run<S: Store>(
    st: &AppState<S>,
    p: &Project,
    task: &Task,
    cwd: &Path,
    folder: &Path,
    links: &[String],
    eff: &[Effective],
) -> Result<Option<Integrated>, Stop> {
    let cfg = Config::of(eff);
    let task = st
        .store
        .task(task.id)
        .await
        .ok()
        .flatten()
        .ok_or(Stop::Withdrawn)?;
    // A rebase left halfway by a restart is undone first.
    abort_rebase(cwd).await;
    if task.branch.is_empty()
        || !branch_exists(folder, &task.branch).await
        || !base_exists(folder, &cfg.base).await
    {
        return Ok(None);
    }
    patch(st, task.id, stage("integrating")).await;
    let mut moved = false;
    loop {
        let task = st
            .store
            .task(task.id)
            .await
            .ok()
            .flatten()
            .ok_or(Stop::Withdrawn)?;
        let outcome = pass(st, p, &task, cwd, folder, links, &cfg).await;
        match outcome {
            Ok(Some(Pass::Done(i))) => return Ok(Some(i)),
            Ok(Some(Pass::Moved)) if !moved => {
                // The base branch moved while the checks ran: once more, from the rebase.
                moved = true;
                event(
                    st,
                    task.id,
                    "the base branch moved meanwhile: integrating again",
                )
                .await;
                let _ = git(cwd, &["reset", "--hard", "HEAD"]).await;
            }
            Ok(Some(Pass::Moved)) => {
                event(
                    st,
                    task.id,
                    "the base branch keeps moving: will try again later",
                )
                .await;
                return Err(Stop::Pause("main_moved"));
            }
            Ok(None) => return Ok(None),
            Err(stop) => {
                abort_rebase(cwd).await;
                return Err(stop);
            }
        }
    }
}

/// One pass: squash, rebase, renumber, check, look, move.
async fn pass<S: Store>(
    st: &AppState<S>,
    p: &Project,
    task: &Task,
    cwd: &Path,
    folder: &Path,
    links: &[String],
    cfg: &Config,
) -> Result<Option<Pass>, Stop> {
    let base_ref = format!("refs/heads/{}", cfg.base);
    let main = rev(folder, &base_ref).await.map_err(conflict)?;
    let Some(from) = own_base(cwd, task, &base_ref).await else {
        return Err(conflict(
            "the task's branch shares no history with the base branch",
        ));
    };
    // (c) One commit per task: whatever the branch holds of its own is squashed into one.
    let count: u64 = git(cwd, &["rev-list", "--count", &format!("{from}..HEAD")])
        .await
        .map_err(conflict)?
        .parse()
        .unwrap_or(0);
    if count == 0 {
        return Ok(None);
    }
    if count > 1 {
        squash(cwd, &from).await.map_err(conflict)?;
        event(st, task.id, format!("squashed {count} commits into one")).await;
    }
    // (d) Rebase onto the base branch's tip; the integrator resolves what Git cannot.
    let tip = rev(cwd, "HEAD").await.map_err(conflict)?;
    rebase(st, p, task, cwd, &main, &from, cfg).await?;
    patch(
        st,
        task.id,
        TaskPatch {
            base_sha: Some(main.clone()),
            ..Default::default()
        },
    )
    .await;
    if let Some(stop) = pipeline::halt_off_cap(st, p.id, task.id).await {
        return Err(stop);
    }
    let ahead = git(cwd, &["rev-list", "--count", &format!("{main}..HEAD")])
        .await
        .map_err(conflict)?;
    if ahead == "0" {
        // The base branch already has this work: nothing to move. The task's commit stays under a ref of its own, so no
        // work is ever only in a commit nothing names.
        let kept = format!("refs/murmuria/dropped/{}", task.id);
        git(cwd, &["update-ref", &kept, &tip])
            .await
            .map_err(conflict)?;
        event(st, task.id, "the work is already in the base branch").await;
        // Closed like any other: left pending, it would hold back every task that touches the same files.
        mark_integrated(st, task.id, &main, None).await;
        return Ok(Some(Pass::Done(Integrated {
            sha: main,
            pushed: false,
        })));
    }
    // (e) Migrations numbered after the base branch's.
    let moves = renumber_migrations(cwd, &main).await.map_err(conflict)?;
    if !moves.is_empty() {
        let list: Vec<String> = moves.iter().map(|(a, b)| format!("{a} -> {b}")).collect();
        event(
            st,
            task.id,
            format!("renumbered migrations: {}", list.join(", ")),
        )
        .await;
    }
    // (f) The project's checks, on the rebased commit.
    let _ = pipeline::install_deps(st, p.id, task.id, cwd, links).await;
    if !cfg.checks.is_empty() {
        let data = st
            .pipeline
            .worktrees
            .parent()
            .unwrap_or(&st.pipeline.worktrees);
        let (target, logs) = (st.pipeline.builds.of(p.id), data.join("logs"));
        let mut mends = 0;
        while let Err(why) = crate::checks::run_all(&cfg.checks, cwd, &target, &logs, task.id).await
        {
            // The guardian ends a heavy build when memory runs short: that says nothing about the change.
            if st.pipeline.memory.was_short(now_ms()) {
                return Err(Stop::Memory);
            }
            if mends >= MAX_MENDS {
                return Err(Stop::Unintegrated("checks", why));
            }
            mends += 1;
            mend(st, p, task, cwd, cfg, (&from, &main), &moves, why, mends).await?;
        }
        event(st, task.id, format!("{} checks passed", cfg.checks.len())).await;
        if let Some(stop) = pipeline::halt_off_cap(st, p.id, task.id).await {
            return Err(stop);
        }
    }
    // (g) Vigía, on the commit that would move the base branch: a clean look is the pass the move needs.
    let found = crate::vigia::check(cwd, &main, "HEAD", links, &cfg.licences, true, &cfg.vetoes)
        .await
        .map_err(|why| Stop::Unintegrated("vigia", why))?;
    let pass = crate::vigia::pass_if_clean(&found)
        .map_err(|found| Stop::Unintegrated("vigia", crate::vigia::summary(&found)))?;
    // (h) Move the base branch, one at a time per repository.
    let lock = repo_lock(folder);
    let guard = lock.lock().await;
    let now_main = rev(folder, &base_ref).await.map_err(conflict)?;
    if now_main != main {
        return Ok(Some(Pass::Moved));
    }
    let new = rev(cwd, "HEAD").await.map_err(conflict)?;
    let count = git(cwd, &["rev-list", "--count", &format!("{main}..{new}")])
        .await
        .map_err(conflict)?;
    if count != "1" {
        return Err(conflict(format!(
            "the task would add {count} commits to {}, not one",
            cfg.base
        )));
    }
    let listing = git(folder, &["worktree", "list", "--porcelain"])
        .await
        .map_err(conflict)?;
    move_base(st, task.id, folder, &listing, cfg, &main, &new, &pass).await?;
    // (i) Publish, when the project allows it.
    let pushed = publish(st, task.id, folder, links, cfg, &main, &new).await;
    drop(guard);
    // (j) The task knows where it ended.
    let touches = git(
        folder,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "-r",
            "-z",
            &new,
        ],
    )
    .await
    .unwrap_or_default();
    let list: Vec<&str> = touches.split('\0').filter(|p| !p.is_empty()).collect();
    let touches = serde_json::to_string(&list).unwrap_or_else(|_| "[]".into());
    mark_integrated(st, task.id, &new, Some(touches)).await;
    let short: String = new.chars().take(7).collect();
    let _ = st
        .store
        .add_task_event(
            task.id,
            "integrated",
            &format!(
                "{short} is on {}{}",
                cfg.base,
                if pushed { " and published" } else { "" }
            ),
        )
        .await;
    Ok(Some(Pass::Done(Integrated { sha: new, pushed })))
}

/// The task's work is on the base branch, at this commit; `touches` lists the files it moved there.
async fn mark_integrated<S: Store>(
    st: &AppState<S>,
    task: i64,
    sha: &str,
    touches: Option<String>,
) {
    patch(
        st,
        task,
        TaskPatch {
            integration: Some("integrated".into()),
            main_sha: Some(sha.to_owned()),
            integrated_at: Some(now_ms()),
            touches,
            ..Default::default()
        },
    )
    .await;
}

/// `reset --soft` to where the task began and one commit with the first commit's message, which also names what each
/// later commit did.
async fn squash(cwd: &Path, from: &str) -> Result<(), String> {
    let range = format!("{from}..HEAD");
    let all = git(cwd, &["rev-list", "--reverse", &range]).await?;
    let first = all.lines().next().unwrap_or_default().to_owned();
    let mut msg = git(cwd, &["log", "-1", "--format=%B", &first]).await?;
    let later = git(
        cwd,
        &[
            "log",
            "--reverse",
            "--format=- %s",
            &format!("{first}..HEAD"),
        ],
    )
    .await?;
    if !later.trim().is_empty() {
        msg = format!(
            "{}\n\nAlso in this change:\n{}",
            msg.trim_end(),
            later.trim()
        );
    }
    git(cwd, &["reset", "--soft", from]).await?;
    commit_with(cwd, &msg, false).await
}

async fn rebase<S: Store>(
    st: &AppState<S>,
    p: &Project,
    task: &Task,
    cwd: &Path,
    main: &str,
    from: &str,
    cfg: &Config,
) -> Result<(), Stop> {
    let mut failed = git(cwd, &["rebase", "--onto", main, from]).await.err();
    let mut attempts = 0;
    let mut retry: Option<detect::Retry> = None;
    while let Some(err) = failed.take() {
        let files = unmerged(cwd).await;
        if files.is_empty() {
            // A resolution that left nothing to commit: the task's change is already there. Only a clean worktree says
            // so: with anything in it the commit failed for another reason, and skipping it would lose the work.
            if rebasing(cwd).await
                && nothing_changed(cwd).await
                && git(cwd, &["rebase", "--skip"]).await.is_ok()
            {
                return Ok(());
            }
            return Err(conflict(format!(
                "Git could not rebase the task onto {}: {}",
                cfg.base,
                first_lines(&err, 3)
            )));
        }
        if attempts >= MAX_RESOLVES {
            return Err(conflict(format!(
                "The conflicts in {} were not resolved after {MAX_RESOLVES} attempts{}",
                files.join(", "),
                retry
                    .as_ref()
                    .map(|r| format!(": {}", first_lines(&r.reason, 3)))
                    .unwrap_or_default()
            )));
        }
        attempts += 1;
        event(
            st,
            task.id,
            format!(
                "conflict in {}: the integrator resolves it ({attempts} of {MAX_RESOLVES})",
                files.join(", ")
            ),
        )
        .await;
        let sides = Sides {
            during: "the rebase of the task onto the base branch".into(),
            theirs: git(
                cwd,
                &[
                    "log",
                    "--format=%h %s",
                    "--max-count=30",
                    &format!("{from}..{main}"),
                ],
            )
            .await
            .unwrap_or_default(),
            ours: git(cwd, &["show", "--stat", "--format=%s", "REBASE_HEAD"])
                .await
                .unwrap_or_default(),
            ..Default::default()
        };
        match resolve_once(
            st,
            p,
            task,
            cwd,
            &cfg.model,
            &cfg.effort,
            &files,
            sides,
            &mut retry,
        )
        .await?
        {
            Some(reason) => failed = Some(reason),
            None => {
                // All it touched, not only the conflicted files: what both sides meant together may need a change
                // elsewhere, and Git goes on with nothing left unstaged.
                git(cwd, &["add", "-A"]).await.map_err(conflict)?;
                failed = git(cwd, &["-c", "core.editor=true", "rebase", "--continue"])
                    .await
                    .err();
            }
        }
    }
    Ok(())
}

/// The checks fail with the task on the base branch and nothing in conflict: the integrator makes the two fit, and what
/// it changed goes into the task's commit. An error when it could not, with the check's own failure first.
#[allow(clippy::too_many_arguments)]
async fn mend<S: Store>(
    st: &AppState<S>,
    p: &Project,
    task: &Task,
    cwd: &Path,
    cfg: &Config,
    (from, main): (&str, &str),
    renumbered: &[(String, String)],
    failure: String,
    turn: usize,
) -> Result<(), Stop> {
    let first = first_lines(&failure, 1);
    event(
        st,
        task.id,
        format!("{first}: the integrator mends it ({turn} of {MAX_MENDS})"),
    )
    .await;
    let list: Vec<String> = renumbered
        .iter()
        .map(|(a, b)| format!("{a} was renamed {b}"))
        .collect();
    let range = format!("{from}..{main}");
    let sides = Sides {
        during: list.join("\n"),
        theirs: git(cwd, &["log", "--format=%h %s", "--max-count=30", &range])
            .await
            .unwrap_or_default(),
        ours: git(cwd, &["show", "--stat", "--format=%s", "HEAD"])
            .await
            .unwrap_or_default(),
        failure: failure.clone(),
    };
    let (model, effort) = (&cfg.model, &cfg.effort);
    let left = resolve_once(st, p, task, cwd, model, effort, &[], sides, &mut None).await?;
    git(cwd, &["add", "-A"]).await.map_err(conflict)?;
    let changed = git(cwd, &["diff", "--cached", "--stat"])
        .await
        .map_err(conflict)?;
    match left {
        None if !changed.is_empty() => {
            git(cwd, &["commit", "-q", "--amend", "--no-edit"])
                .await
                .map_err(conflict)?;
            event(st, task.id, format!("mended:\n{changed}")).await;
            Ok(())
        }
        left => {
            // Half a mend is never kept: the task's commit stays as it was reviewed.
            let _ = git(cwd, &["reset", "-q", "--hard", "HEAD"]).await;
            let why = left.unwrap_or_else(|| "the integrator changed nothing".into());
            Err(Stop::Unintegrated("checks", format!("{failure}\n{why}")))
        }
    }
}

/// What the integrator is told of the two sides of a conflict.
#[derive(Default)]
pub(crate) struct Sides {
    /// What Git was doing: the rebase onto the base branch, or merging one part of a work order.
    pub(crate) during: String,
    /// What the other side changed, in short.
    pub(crate) theirs: String,
    /// What the side coming in changed, in short.
    pub(crate) ours: String,
    /// The check that fails with both sides together, when nothing conflicts.
    pub(crate) failure: String,
}

/// One call of the integrator on the files Git could not merge in `cwd`, with its run recorded. None when it
/// resolved every file and left no marker; otherwise why not, with `retry` set for the next attempt. A limit, a stall
/// or a missing CLI stop the task the usual way, and so does a stop that came meanwhile.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn resolve_once<S: Store>(
    st: &AppState<S>,
    p: &Project,
    task: &Task,
    cwd: &Path,
    model: &str,
    effort: &str,
    files: &[String],
    sides: Sides,
    retry: &mut Option<detect::Retry>,
) -> Result<Option<String>, Stop> {
    let call = crate::outage::gather::Call {
        project: p.id,
        role: "integrator",
        model,
        tools: true,
    };
    let seat = crate::outage::gather::seat(st, call)
        .await
        .map_err(Stop::Cap)?;
    let launch = Launch::seated(p.id, task.id, "integrator", &seat, effort);
    let input = ResolveInput {
        task: task.clone(),
        during: sides.during,
        conflicts: files.to_vec(),
        main_log: sides.theirs,
        task_stat: sides.ours,
        failure: sides.failure,
        rules: crate::work::owner_rules(&st.store, p.id).await,
        lessons: st
            .store
            .lessons(
                p.id,
                Some(department(task)),
                true,
                pipeline::LESSONS_IN_PROMPT,
            )
            .await
            .unwrap_or_default()
            .into_iter()
            .rev()
            .map(|l| l.text)
            .collect(),
        cwd: cwd.to_path_buf(),
        model: launch.model.clone(),
        effort: launch.effort.clone(),
        retry: retry.take(),
    };
    let reason = match st.pipeline.worker.resolve(input).await {
        Ok(out) => {
            let note: String = out.summary.chars().take(300).collect();
            let end = Ending {
                note,
                ..Default::default()
            };
            pipeline::record(st, &launch, &out.reply, out.resolved, end).await;
            if let Some(stop) = pipeline::halt_on(st, p.id, task.id, &launch.model).await {
                return Err(stop);
            }
            let marked = files_with_markers(cwd, files);
            if out.resolved && marked.is_empty() {
                return Ok(None);
            }
            if out.resolved {
                format!("conflict markers are still in {}", marked.join(", "))
            } else {
                format!(
                    "the integrator could not resolve it: {}",
                    first_lines(&out.summary, 3)
                )
            }
        }
        Err(CallError::Failed(why) | CallError::Cut(why)) => {
            let end = Ending {
                note: why.chars().take(300).collect(),
                ..Default::default()
            };
            let spent = crate::claude::take_spent(&st.pipeline.procs, launch.key);
            pipeline::record(st, &launch, &spent, false, end).await;
            if let Some(stop) = pipeline::halt_on(st, p.id, task.id, &launch.model).await {
                return Err(stop);
            }
            why
        }
        // A limit, a stall, a missing CLI: the usual ways a call stops a task.
        Err(e) => {
            return Err(
                pipeline::failure(st, &launch, None, pipeline::MAX_ROUNDS, e)
                    .await
                    .err()
                    .unwrap_or_else(|| conflict("the integrator failed")),
            );
        }
    };
    *retry = Some(detect::Retry {
        open: RETRY_UNRESOLVED,
        reason: reason.clone(),
    });
    Ok(Some(reason))
}

/// The files that still hold the markers of a conflict.
fn files_with_markers(cwd: &Path, files: &[String]) -> Vec<String> {
    files
        .iter()
        .filter(|f| {
            std::fs::read(cwd.join(f))
                .map(|b| conflict_markers(&String::from_utf8_lossy(&b)))
                .unwrap_or(false)
        })
        .cloned()
        .collect()
}

/// Number the migrations the task adds after the base branch's, in every `migrations` folder, replace their old
/// names in the other files the task changed, and amend the commit. Returns the renames.
async fn renumber_migrations(cwd: &Path, main: &str) -> Result<Vec<(String, String)>, String> {
    let added = git(
        cwd,
        &["diff", "--name-only", "--diff-filter=A", "-z", main, "HEAD"],
    )
    .await?;
    let mut folders: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in added.split('\0').filter(|p| !p.is_empty()) {
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        if dir.rsplit('/').next() == Some("migrations") && migration(name).is_some() {
            folders
                .entry(dir.to_owned())
                .or_default()
                .push(name.to_owned());
        }
    }
    let mut moves: Vec<(String, String)> = Vec::new();
    for (dir, names) in &folders {
        let there = git(cwd, &["ls-tree", "--name-only", main, &format!("{dir}/")]).await?;
        let have: Vec<&str> = there.lines().filter_map(|l| l.rsplit('/').next()).collect();
        let added: Vec<&str> = names.iter().map(String::as_str).collect();
        for (old, new) in renumber(&have, &added) {
            git(
                cwd,
                &["mv", &format!("{dir}/{old}"), &format!("{dir}/{new}")],
            )
            .await?;
            moves.push((format!("{dir}/{old}"), format!("{dir}/{new}")));
        }
    }
    if moves.is_empty() {
        return Ok(moves);
    }
    // The old names, where the task's other files mention them.
    let changed = git(
        cwd,
        &[
            "diff",
            "--name-only",
            "--diff-filter=ACMR",
            "-z",
            main,
            "HEAD",
        ],
    )
    .await?;
    for path in changed.split('\0').filter(|p| !p.is_empty()) {
        let Ok(text) = std::fs::read_to_string(cwd.join(path)) else {
            continue;
        };
        let mut now = text.clone();
        for (old, new) in &moves {
            let (old, new) = (
                old.rsplit('/').next().unwrap_or(old),
                new.rsplit('/').next().unwrap_or(new),
            );
            now = replace_name(&now, old, new);
        }
        if now != text {
            std::fs::write(cwd.join(path), now).map_err(|e| e.to_string())?;
        }
    }
    git(cwd, &["add", "-A"]).await?;
    git(cwd, &["commit", "-q", "--amend", "--no-edit"]).await?;
    Ok(moves)
}

/// Move the base branch from `main` to `new`, which Vigía passed. Someone who has the base branch open (the owner's
/// working copy) sees their files move with it, and a change of theirs that is in the way stops the merge, which then
/// waits; otherwise the branch moves only if it still is at `main`.
#[allow(clippy::too_many_arguments)]
async fn move_base<S: Store>(
    st: &AppState<S>,
    task: i64,
    folder: &Path,
    listing: &str,
    cfg: &Config,
    main: &str,
    new: &str,
    _pass: &crate::vigia::Pass,
) -> Result<(), Stop> {
    match checked_out(listing, &cfg.base) {
        Some(at) => {
            if let Err(why) = git(&at, &["merge", "--ff-only", new]).await {
                event(
                    st,
                    task,
                    format!("the base branch is busy: {}", first_lines(&why, 2)),
                )
                .await;
                return Err(Stop::Pause("main_busy"));
            }
        }
        None => {
            let base_ref = format!("refs/heads/{}", cfg.base);
            git(folder, &["update-ref", &base_ref, new, main])
                .await
                .map_err(conflict)?;
        }
    }
    Ok(())
}

/// Vigía's answer on what a push would send, as the pass the push needs or the reason it is not published.
pub(crate) fn push_pass(
    looked: Result<Vec<crate::vigia::Finding>, String>,
) -> Result<crate::vigia::Pass, String> {
    match looked {
        Ok(found) => crate::vigia::pass_if_clean(&found)
            .map_err(|found| format!("Vigía stopped the push: {}", crate::vigia::summary(&found))),
        Err(why) => Err(format!("Vigía could not look: {why}")),
    }
}

/// Push `refspec` of the repository at `repo` to `remote`, which Vigía passed.
async fn push(
    repo: &Path,
    remote: &str,
    refspec: &str,
    _pass: &crate::vigia::Pass,
) -> Result<String, String> {
    git(repo, &["push", remote, refspec]).await
}

/// Push the base branch and the linked repositories that have an upstream, each after Vigía has looked at what goes
/// out. A push that fails leaves the work integrated locally; it says so in the task's history and the next
/// integration (or the sweep) tries again. True when the base branch was pushed.
async fn publish<S: Store>(
    st: &AppState<S>,
    task: i64,
    folder: &Path,
    links: &[String],
    cfg: &Config,
    before: &str,
    new: &str,
) -> bool {
    if !cfg.push {
        return false;
    }
    if git(folder, &["remote", "get-url", &cfg.remote])
        .await
        .is_err()
    {
        event(
            st,
            task,
            format!("not published: no remote called {}", cfg.remote),
        )
        .await;
        return false;
    }
    let _ = git(folder, &["fetch", "--quiet", &cfg.remote, &cfg.base]).await;
    let known = format!("refs/remotes/{}/{}", cfg.remote, cfg.base);
    let from = rev(folder, &known)
        .await
        .unwrap_or_else(|_| before.to_owned());
    let mut pushed = false;
    let looked =
        crate::vigia::check(folder, &from, new, links, &cfg.licences, false, &cfg.vetoes).await;
    match push_pass(looked) {
        Ok(pass) => match push(folder, &cfg.remote, &cfg.base, &pass).await {
            Ok(_) => pushed = true,
            Err(why) => event(st, task, format!("not published: {}", first_lines(&why, 2))).await,
        },
        Err(why) => event(st, task, format!("not published: {why}")).await,
    }
    // The linked repositories (private notes): the commit made for this task is already in each; push it.
    for rel in pipeline::shared_repos(folder, links) {
        let real = folder.join(rel);
        let Ok(upstream) = git(
            &real,
            &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
        )
        .await
        else {
            continue;
        };
        let Some((remote, branch)) = upstream.split_once('/') else {
            continue;
        };
        let ahead = git(&real, &["rev-list", "--count", "@{u}..HEAD"])
            .await
            .unwrap_or_default();
        if ahead.is_empty() || ahead == "0" {
            continue;
        }
        let looked = crate::vigia::check(
            &real,
            "@{u}",
            "HEAD",
            &[],
            &cfg.licences,
            false,
            &cfg.vetoes,
        )
        .await;
        match push_pass(looked) {
            Ok(pass) => {
                let target = format!("HEAD:refs/heads/{branch}");
                if let Err(why) = push(&real, remote, &target, &pass).await {
                    event(
                        st,
                        task,
                        format!("{rel} not published: {}", first_lines(&why, 2)),
                    )
                    .await;
                }
            }
            Err(why) => event(st, task, format!("{rel} not published: {why}")).await,
        }
    }
    pushed
}

// ---- After the task -------------------------------------------------------------------------------------------

/// A task is integrated and the coach has read its worktree: the worktree and the branch go (the local branch, and
/// the remote's when the project publishes and one is there), and the sweep drops any other branch already in the
/// base branch.
pub(crate) async fn clean_up<S: Store>(st: &AppState<S>, p: &Project, task: &Task) {
    let folder = PathBuf::from(p.folder.clone().unwrap_or_default());
    if !pipeline::is_repo(&folder).await {
        return;
    }
    let cfg = config_of(st, p.id).await;
    let lock = repo_lock(&folder);
    let _held = lock.lock().await;
    let branch = task.branch.clone();
    if branch.starts_with("task/") && in_main_branch(&folder, &cfg.base, &branch).await {
        for w in pipeline::remove_worktree(Some(&folder), &st.pipeline.worktrees, p.id, task).await
        {
            crate::steps::note(format!("task {}: cleanup: {w}", task.id));
        }
        if cfg.push {
            remove_remote_branch(&folder, &cfg, &branch).await;
        }
    } else if !branch.is_empty() {
        crate::steps::note(format!(
            "task {}: branch {branch} is kept: its work is not in {} yet",
            task.id, cfg.base
        ));
    }
    sweep_locked(st, p, &folder, &cfg).await;
}

/// A branch is in the base branch, or is gone.
async fn in_main_branch(folder: &Path, base: &str, branch: &str) -> bool {
    !branch_exists(folder, branch).await || branch_in_main(folder, base, branch).await
}

async fn remove_remote_branch(folder: &Path, cfg: &Config, branch: &str) {
    let listed = git(
        folder,
        &[
            "ls-remote",
            "--heads",
            &cfg.remote,
            &format!("refs/heads/{branch}"),
        ],
    )
    .await;
    if listed.is_ok_and(|l| !l.trim().is_empty()) {
        let _ = git(folder, &["push", &cfg.remote, "--delete", branch]).await;
    }
}

/// Delete every `task/` and `kept/` branch whose work is already in the base branch, locally and (when the project
/// publishes) on the remote. A branch with a single `+` line in `git cherry` holds work that is not there, and is
/// never touched; neither is one that a task still working on it owns. A done task whose branch turns out to be in
/// the base branch (the owner merged it by hand) is marked integrated. Returns the branches deleted.
pub async fn sweep<S: Store>(st: &AppState<S>, p: &Project, folder: &Path) -> Vec<String> {
    if !pipeline::is_repo(folder).await {
        return Vec::new();
    }
    let cfg = config_of(st, p.id).await;
    let lock = repo_lock(folder);
    let _held = lock.lock().await;
    sweep_locked(st, p, folder, &cfg).await
}

async fn sweep_locked<S: Store>(
    st: &AppState<S>,
    p: &Project,
    folder: &Path,
    cfg: &Config,
) -> Vec<String> {
    let mut deleted = Vec::new();
    if !base_exists(folder, &cfg.base).await {
        return deleted;
    }
    let tasks = st.store.tasks(p.id).await.unwrap_or_default();
    let live: Vec<&str> = tasks
        .iter()
        .filter(|t| t.state != "done" && t.state != "cancelled" && !t.branch.is_empty())
        .map(|t| t.branch.as_str())
        .collect();
    let protected = |b: &str| {
        b == cfg.base
            || b == "main"
            || b == "release"
            || !(b.starts_with("task/") || b.starts_with("kept/"))
    };
    // Local branches.
    let local = git(
        folder,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads/task",
            "refs/heads/kept",
        ],
    )
    .await
    .unwrap_or_default();
    for b in local.lines().map(str::trim).filter(|b| !b.is_empty()) {
        if protected(b) || live.contains(&b) || !branch_in_main(folder, &cfg.base, b).await {
            continue;
        }
        match git(folder, &["branch", "-D", b]).await {
            Ok(_) => {
                crate::steps::note(format!(
                    "project {}: branch {b} is in {}: deleted",
                    p.id, cfg.base
                ));
                deleted.push(b.to_owned());
            }
            Err(e) => crate::steps::note(format!("project {}: branch {b} not deleted: {e}", p.id)),
        }
    }
    // The remote's, after a fetch that forgets what it no longer has.
    if cfg.push
        && git(folder, &["remote", "get-url", &cfg.remote])
            .await
            .is_ok()
    {
        let _ = git(folder, &["fetch", "--prune", "--quiet", &cfg.remote]).await;
        let remote = git(
            folder,
            &[
                "for-each-ref",
                "--format=%(refname:short)",
                &format!("refs/remotes/{}/task", cfg.remote),
                &format!("refs/remotes/{}/kept", cfg.remote),
            ],
        )
        .await
        .unwrap_or_default();
        let prefix = format!("{}/", cfg.remote);
        for r in remote.lines().map(str::trim) {
            let Some(name) = r.strip_prefix(&prefix) else {
                continue;
            };
            if protected(name)
                || live.contains(&name)
                || !branch_in_main(folder, &cfg.base, r).await
            {
                continue;
            }
            if git(folder, &["push", &cfg.remote, "--delete", name])
                .await
                .is_ok()
            {
                crate::steps::note(format!(
                    "project {}: remote branch {name} is in {}: deleted",
                    p.id, cfg.base
                ));
                deleted.push(format!("{}/{name}", cfg.remote));
            }
        }
    }
    // Tasks the owner merged by hand: their work is in the base branch, so nothing waits for them any more.
    for t in tasks.iter().filter(|t| {
        matches!(t.state.as_str(), "done" | "blocked")
            && matches!(t.integration.as_str(), "pending" | "failed")
            && !t.branch.is_empty()
    }) {
        let there = branch_exists(folder, &t.branch).await;
        let gone_and_deleted = deleted.contains(&t.branch);
        if (there && branch_in_main(folder, &cfg.base, &t.branch).await) || gone_and_deleted {
            let sha = rev(folder, &format!("refs/heads/{}", cfg.base))
                .await
                .unwrap_or_default();
            patch(
                st,
                t.id,
                TaskPatch {
                    state: (t.state == "blocked").then(|| "done".to_owned()),
                    stage: (t.state == "blocked").then(|| "done".to_owned()),
                    integration: Some("integrated".into()),
                    main_sha: Some(sha),
                    integrated_at: Some(now_ms()),
                    ..Default::default()
                },
            )
            .await;
            let _ = st
                .store
                .add_task_event(
                    t.id,
                    "integrated",
                    "its work was already in the base branch",
                )
                .await;
        }
    }
    deleted
}

/// The sweep of every project whose folder is a repository, at startup.
pub async fn sweep_all<S: Store>(st: &AppState<S>) {
    for p in st.store.projects().await.unwrap_or_default() {
        let Some(folder) = p.folder.clone().filter(|f| !f.trim().is_empty()) else {
            continue;
        };
        let folder = PathBuf::from(folder);
        if !folder.is_dir() {
            continue;
        }
        let gone = sweep(st, &p, &folder).await;
        if !gone.is_empty() {
            crate::steps::note(format!(
                "project {}: the sweep deleted {}",
                p.id,
                gone.join(", ")
            ));
        }
    }
}

// ---- The scheduler --------------------------------------------------------------------------------------------

/// The paths in the output of `git status --porcelain -z`. Each entry is a two-letter status, a space and a path; a
/// rename or copy (`R`, `C`) is followed by one more entry that is only the original path, with no status. Nothing
/// is sliced by byte position, so a path with multibyte characters is safe.
pub fn porcelain_paths(out: &str) -> Vec<String> {
    let mut paths = Vec::new();
    let mut entries = out.split('\0').filter(|e| !e.is_empty());
    while let Some(e) = entries.next() {
        let mut chars = e.chars();
        let (x, y) = (chars.next(), chars.next());
        let path: String = chars.skip(1).collect();
        if path.is_empty() {
            continue;
        }
        paths.push(path);
        if matches!(x, Some('R' | 'C')) || matches!(y, Some('R' | 'C')) {
            entries.next();
        }
    }
    paths
}

/// The queued tasks of a project that must wait: they touch what a finished but not yet integrated branch touches
/// (a task whose integration is pending or failed). A task's own branch never holds it back, and a branch whose
/// touched paths are not known yet holds back everything. Queued tasks have not run, so their list is empty and
/// they count as touching everything: while a branch is pending or failed, the whole queue of its project waits
/// behind it (on purpose: an unknown overlap is the safe answer, and the failure notice says so).
pub async fn held<S: PipelineStore>(store: &S, project: i64) -> Vec<i64> {
    let rows = store.integration_view(project).await.unwrap_or_default();
    let touches = |t: &str| serde_json::from_str::<Vec<String>>(t).unwrap_or_default();
    let open: Vec<_> = rows
        .iter()
        .filter(|r| matches!(r.integration.as_str(), "pending" | "failed"))
        .collect();
    rows.iter()
        .filter(|r| r.state == "todo")
        // A task that has its own finished work waiting is never held: it is the one being waited for.
        .filter(|r| !matches!(r.integration.as_str(), "pending" | "failed"))
        .filter(|r| {
            let mine = touches(&r.touches);
            open.iter()
                .any(|o| o.id != r.id && overlaps(&mine, &touches(&o.touches)))
        })
        .map(|r| r.id)
        .collect()
}

// ---- Leftovers ------------------------------------------------------------------------------------------------

/// A cancelled task's unfinished work is never lost: uncommitted changes are committed as work in progress, the
/// branch is renamed `kept/<id>-<slug>`, the worktree goes, and the owner gets a decision (keep it or discard it).
/// A task with nothing left to keep is left as it is. A work order has nothing of its own: its branch is its piece's.
/// Returns the kept branch.
pub async fn leftovers<S: Store>(st: &AppState<S>, task_id: i64) -> Option<String> {
    let task = st.store.task(task_id).await.ok().flatten()?;
    if task.state != "cancelled"
        || task.parent_id.is_some()
        || matches!(task.integration.as_str(), "integrated" | "kept")
        || task.branch.is_empty()
    {
        return None;
    }
    let p = st.store.project(task.project_id).await.ok().flatten()?;
    let folder = PathBuf::from(p.folder.clone().filter(|f| !f.trim().is_empty())?);
    if !pipeline::is_repo(&folder).await {
        return None;
    }
    let cfg = config_of(st, p.id).await;
    let links: Vec<String> = {
        let global = st.store.settings(None).await.unwrap_or_default();
        let local = st.store.settings(Some(p.id)).await.unwrap_or_default();
        pipeline::setting(
            &crate::settings::effective(&global, &local),
            "worktree.links",
        )
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
    };
    let lock = repo_lock(&folder);
    let _held = lock.lock().await;
    let wt = st
        .pipeline
        .worktrees
        .join(format!("p{}", p.id))
        .join(format!("t{}", task.id));
    let has_wt = wt.join(".git").exists();
    if !branch_exists(&folder, &task.branch).await {
        return None;
    }
    let linked: Vec<String> = links
        .iter()
        .filter_map(|l| pipeline::clean_link(l))
        .map(|l| l.to_owned())
        .collect();
    let dirty = if has_wt {
        porcelain_paths(
            &git(&wt, &["status", "--porcelain", "-z"])
                .await
                .unwrap_or_default(),
        )
        .iter()
        .map(|p| normal_path(p))
        .filter(|path| {
            !linked.iter().any(|l| {
                *path == normal_path(l) || path.starts_with(&format!("{}/", normal_path(l)))
            })
        })
        .count()
            > 0
    } else {
        false
    };
    let unmerged_work = !branch_in_main(&folder, &cfg.base, &task.branch).await;
    if !dirty && !unmerged_work {
        return None;
    }
    if dirty {
        let msg = format!(
            "Work in progress on task {} (cancelled)\n\n{}",
            task.id, task.title
        );
        let committed = async {
            git(&wt, &["add", "-A"]).await?;
            commit_with(&wt, &msg, false).await
        }
        .await;
        if committed.is_err() {
            // A hook refused it (the lookout, say): the work is kept all the same; the branch is never pushed.
            let file = wt.join(".git-murmuria-msg");
            let _ = std::fs::write(&file, &msg);
            let f = file.to_string_lossy().to_string();
            let again = git(&wt, &["commit", "-q", "--no-verify", "-F", &f]).await;
            let _ = std::fs::remove_file(&file);
            if let Err(why) = again {
                crate::steps::note(format!(
                    "task {}: the unfinished work could not be kept: {why}",
                    task.id
                ));
                return None;
            }
        }
    }
    if has_wt {
        let _ = pipeline::folders::take_down(Some(&folder), &wt).await;
        let _ = git(&folder, &["worktree", "prune"]).await;
    }
    let mut kept = kept_name(&task.branch);
    let mut n = 1;
    while branch_exists(&folder, &kept).await && kept != task.branch {
        n += 1;
        kept = format!("{}-{n}", kept_name(&task.branch));
    }
    if kept != task.branch
        && git(&folder, &["branch", "-m", &task.branch, &kept])
            .await
            .is_err()
    {
        kept = task.branch.clone();
    }
    let files = git(
        &folder,
        &["diff", "--name-only", &format!("{}...{kept}", cfg.base)],
    )
    .await
    .unwrap_or_default();
    patch(
        st,
        task.id,
        TaskPatch {
            branch: Some(kept.clone()),
            integration: Some("kept".into()),
            ..Default::default()
        },
    )
    .await;
    let _ = st
        .store
        .add_task_event(
            task.id,
            "integration",
            &format!("unfinished work kept on {kept}"),
        )
        .await;
    match st
        .store
        .add_kept_decision(&task, kept_decision(&task, &kept, &files))
        .await
    {
        Ok(id) => {
            crate::steps::note(format!(
                "task {}: its work is kept on {kept}; decision {id} asks what to do",
                task.id
            ));
            for k in ["tasks", "projects", "decisions"] {
                st.emit(k, p.id, json!({}));
            }
            crate::drafts::spawn_writer(st.clone(), p.id);
        }
        Err(e) => crate::steps::note(format!(
            "task {}: the question about {kept} was not stored: {e}",
            task.id
        )),
    }
    Some(kept)
}

/// The question the owner is asked about a cancelled task's kept work, as the integrator drafts it (the lead writes
/// it for the owner). The options' order is the order of `KEPT_EFFECTS`.
pub fn kept_decision(task: &Task, branch: &str, files: &str) -> NewDecision {
    let shown: Vec<&str> = files.lines().take(12).collect();
    let more = files.lines().count().saturating_sub(shown.len());
    let option = |label: &str,
                  summary: &str,
                  body: &str,
                  pros: &str,
                  cons: &str,
                  recommended: bool,
                  i: usize| NewOption {
        label: label.into(),
        summary: summary.into(),
        body: body.into(),
        pros: pros.into(),
        cons: cons.into(),
        recommended,
        effect: KEPT_EFFECTS[i].into(),
        ..Default::default()
    };
    NewDecision {
        title: format!("What to do with the unfinished work of «{}»", task.title),
        summary: format!(
            "The integrator asks: task #{} was cancelled with work that is not in the base branch; keep it or discard it.",
            task.id
        ),
        context: format!(
            "Task #{} «{}» was cancelled while it had work that is not in the base branch. Murmuria saved it on the \
             branch {branch} (uncommitted changes became one work-in-progress commit) and removed the task's worktree. \
             Why it is asked: nothing that holds work is deleted without asking. What it improves: the branch list stays \
             honest, and the work is neither lost nor left around by accident.\n\nFiles changed: {}{}",
            task.id,
            task.title,
            if shown.is_empty() {
                "none".to_owned()
            } else {
                shown.join(", ")
            },
            if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            }
        ),
        kind: "process".into(),
        asked_by: KEPT_ASKER.into(),
        recommendation: "Keeping it costs nothing and loses nothing; it can be discarded later."
            .into(),
        options: vec![
            option(
                "Keep the branch",
                "The work stays on its kept branch, for later.",
                &format!(
                    "The branch {branch} stays as it is; a retry of the task continues from it."
                ),
                "Nothing is lost; the task can resume from it",
                "The branch stays in the list until it is decided",
                true,
                0,
            ),
            option(
                "Discard the work",
                "The kept branch is deleted.",
                &format!(
                    "The branch {branch} is deleted from this computer; the work cannot be recovered."
                ),
                "The branch list stays clean",
                "The work is gone for good",
                false,
                1,
            ),
        ],
        ..Default::default()
    }
}

/// The owner answered a decision about kept work: discarding deletes the kept branch (only a `kept/` one, and only
/// while the task still holds it); keeping changes nothing. False when the decision is not about kept work.
pub async fn owner_chose<S: Store>(st: &AppState<S>, d: &crate::work::Decision) -> bool {
    let Ok(Some(task_id)) = st.store.kept_task_of(d.id).await else {
        return false;
    };
    let effect = d
        .options
        .iter()
        .find(|o| Some(o.id) == d.chosen)
        .map(|o| o.effect.as_str())
        .unwrap_or_default();
    if effect != "drop_work" {
        return true;
    }
    let Some(task) = st.store.task(task_id).await.ok().flatten() else {
        return true;
    };
    if task.integration != "kept" || !task.branch.starts_with("kept/") {
        return true;
    }
    let Some(p) = st.store.project(task.project_id).await.ok().flatten() else {
        return true;
    };
    let Some(folder) = p
        .folder
        .clone()
        .filter(|f| !f.trim().is_empty())
        .map(PathBuf::from)
    else {
        return true;
    };
    let lock = repo_lock(&folder);
    let _held = lock.lock().await;
    if branch_exists(&folder, &task.branch).await {
        match git(&folder, &["branch", "-D", &task.branch]).await {
            Ok(_) => crate::steps::note(format!(
                "task {}: the owner discarded {}",
                task.id, task.branch
            )),
            Err(e) => {
                crate::steps::note(format!(
                    "task {}: {} not deleted: {e}",
                    task.id, task.branch
                ));
                return true;
            }
        }
    }
    patch(
        st,
        task.id,
        TaskPatch {
            branch: Some(String::new()),
            integration: Some(String::new()),
            ..Default::default()
        },
    )
    .await;
    let _ = st
        .store
        .add_task_event(
            task.id,
            "integration",
            &format!("the owner discarded {}", task.branch),
        )
        .await;
    st.emit("tasks", p.id, json!({}));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn a_colliding_migration_moves_after_the_base_branchs_highest() {
        let main = ["0001_schema.sql", "0004_x.sql", "0005_a.sql"];
        assert_eq!(
            renumber(&main, &["0005_b.sql"]),
            vec![("0005_b.sql".to_owned(), "0006_b.sql".to_owned())]
        );
        // Not colliding: it keeps its number.
        assert!(renumber(&main, &["0006_b.sql", "0009_c.sql"]).is_empty());
    }

    #[test]
    fn a_number_below_the_highest_of_the_base_branch_moves_too() {
        // It would run out of order on a new database: 0003 is below the 0005 already applied.
        let main = ["0001_a.sql", "0005_e.sql"];
        assert_eq!(
            renumber(&main, &["0003_late.sql"]),
            vec![("0003_late.sql".to_owned(), "0006_late.sql".to_owned())]
        );
    }

    #[test]
    fn several_added_files_keep_their_order_and_the_digit_width() {
        let main = ["0019_departments.sql", "0021_requests.sql"];
        let moved = renumber(
            &main,
            &["0019_drafts.sql", "0020_more.sql", "0021_third.sql"],
        );
        assert_eq!(
            moved,
            vec![
                ("0019_drafts.sql".to_owned(), "0022_drafts.sql".to_owned()),
                ("0020_more.sql".to_owned(), "0023_more.sql".to_owned()),
                ("0021_third.sql".to_owned(), "0024_third.sql".to_owned()),
            ]
        );
        // Two added files with the same number: the first stays, the second and what follows move on.
        let moved = renumber(&["0004_x.sql"], &["0005_a.sql", "0005_b.sql", "0006_c.sql"]);
        assert_eq!(
            moved,
            vec![
                ("0005_b.sql".to_owned(), "0006_b.sql".to_owned()),
                ("0006_c.sql".to_owned(), "0007_c.sql".to_owned()),
            ]
        );
        // Digits are kept as written, and grow only when they must.
        assert_eq!(
            renumber(&["99_x.sql"], &["07_y.sql"]),
            vec![("07_y.sql".to_owned(), "100_y.sql".to_owned())]
        );
        assert_eq!(
            renumber(&["0009_x.sql"], &["0003_y.sql"]),
            vec![("0003_y.sql".to_owned(), "0010_y.sql".to_owned())]
        );
        // Whatever order they arrive in, they are numbered in their own order.
        assert_eq!(
            renumber(&["0002_x.sql"], &["0002_b.sql", "0001_a.sql"]),
            renumber(&["0002_x.sql"], &["0001_a.sql", "0002_b.sql"])
        );
    }

    #[test]
    fn a_name_with_extra_underscores_keeps_all_of_it() {
        let moved = renumber(&["0005_a.sql"], &["0005_add_task_events_v2.sql"]);
        assert_eq!(
            moved,
            vec![(
                "0005_add_task_events_v2.sql".to_owned(),
                "0006_add_task_events_v2.sql".to_owned()
            )]
        );
    }

    #[test]
    fn files_that_are_not_migrations_are_left_out() {
        let moved = renumber(
            &["0005_a.sql", "notes.md"],
            &[
                "0005_b.sql",
                "readme.sql",
                "0005.sql",
                "_x.sql",
                "0005_c.txt",
                "00a5_d.sql",
                "0005_.sql",
            ],
        );
        assert_eq!(
            moved,
            vec![("0005_b.sql".to_owned(), "0006_b.sql".to_owned())]
        );
        assert!(renumber(&[], &[]).is_empty());
        // With nothing on the base branch, number 1 is the first free one.
        assert!(renumber(&[], &["0001_a.sql"]).is_empty());
    }

    #[test]
    fn a_name_is_replaced_where_it_stands_alone() {
        let text = "include_str!(\"../migrations/0005_b.sql\") and 10005_b.sql and x0005_b.sql and 0005_b.sql.bak";
        assert_eq!(
            replace_name(text, "0005_b.sql", "0006_b.sql"),
            "include_str!(\"../migrations/0006_b.sql\") and 10005_b.sql and x0005_b.sql and 0006_b.sql.bak"
        );
        assert_eq!(
            replace_name("0005_b.sql 0005_b.sql", "0005_b.sql", "0006_b.sql"),
            "0006_b.sql 0006_b.sql"
        );
        assert_eq!(
            replace_name("nothing here", "0005_b.sql", "x"),
            "nothing here"
        );
    }

    #[test]
    fn paths_overlap_by_whole_components() {
        // An empty list is not known yet: it overlaps everything.
        assert!(overlaps(&[], &s(&["a"])) && overlaps(&s(&["a"]), &[]) && overlaps(&[], &[]));
        let core = s(&["crates/core"]);
        assert!(overlaps(&core, &s(&["crates/core/src/x.rs"])));
        assert!(overlaps(&s(&["crates/core/src/x.rs"]), &core));
        assert!(overlaps(&core, &s(&["crates/core"])));
        assert!(!overlaps(&core, &s(&["crates/core2/src/x.rs"])));
        assert!(!overlaps(&core, &s(&["crates/cor"])));
        assert!(!overlaps(
            &s(&["ui/a.ts"]),
            &s(&["crates/core/a.rs", "ui/b.ts"])
        ));
        assert!(overlaps(
            &s(&["ui/a.ts", "x/y"]),
            &s(&["crates/core/a.rs", "ui/a.ts"])
        ));
        // Slashes either way, and stray ones at the ends.
        assert!(overlaps(
            &s(&["crates\\core\\src\\x.rs"]),
            &s(&["crates/core/"])
        ));
        assert!(overlaps(
            &s(&["/crates/core"]),
            &s(&["crates/core/src/x.rs"])
        ));
    }

    #[test]
    fn a_branch_is_in_main_when_cherry_has_no_plus_line() {
        assert!(in_main(""));
        assert!(in_main("\n"));
        assert!(in_main("- 1a2b3c\n- 4d5e6f"));
        assert!(!in_main("+ 1a2b3c"));
        assert!(!in_main("- 1a2b3c\n+ 4d5e6f\n- 7a8b9c"));
        assert!(!in_main("+ 1a2b3c\n- 4d5e6f"));
    }

    #[test]
    fn porcelain_entries_are_read_by_character_and_a_rename_adds_its_old_path() {
        let out = "?? éé.txt\0 M src/a.rs\0R  new name.rs\0old name.rs\0A  ñ/x\0";
        assert_eq!(
            porcelain_paths(out),
            ["éé.txt", "src/a.rs", "new name.rs", "ñ/x"]
        );
        // An entry cut short never panics.
        assert!(porcelain_paths("é\0?\0").is_empty());
        assert!(porcelain_paths("").is_empty());
    }

    #[test]
    fn signature_lines_are_found_in_any_case() {
        let msg = "Add a thing\n\nCo-authored-by: A <a@example.com>\nCO-AUTHORED-BY: B <b@example.com>\n  🤖 generated WITH a tool\nSigned off in spirit";
        assert_eq!(veto_lines(msg).len(), 3);
        assert!(veto_lines("Fix the co-authored-by parser\n\nGenerate it").is_empty());
        // Prose that only says it is not a signature; the tool trailer with a link is, wherever it stands.
        assert!(veto_lines("Add bindings\n\nBindings generated with prost.").is_empty());
        assert_eq!(
            veto_lines("Add it\n\nSee output generated with [a tool](https://example.com)").len(),
            1
        );
        assert!(veto_lines("").is_empty());
    }

    #[test]
    fn conflict_markers_need_an_opening_and_a_closing_line() {
        let open = ["<<<<<<<", " HEAD"].concat();
        let close = [">>>>>>>", " task"].concat();
        let both = format!("a\n{open}\nours\n=======\ntheirs\n{close}\nb");
        assert!(conflict_markers(&both));
        assert!(!conflict_markers("Title\n=======\ntext"));
        assert!(!conflict_markers(&format!("{open}\nonly the opening")));
        assert!(!conflict_markers(&format!("  {open}\n  {close}")));
        assert!(!conflict_markers(""));
    }

    #[test]
    fn the_folder_with_the_base_branch_open_is_found_in_the_worktree_list() {
        let list = "worktree C:/work/repo\nHEAD abc\nbranch refs/heads/main\n\nworktree C:/data/p1/t3\nHEAD def\nbranch refs/heads/task/3-x\n\nworktree C:/data/p1/t4\nHEAD 123\ndetached\n";
        assert_eq!(
            checked_out(list, "main"),
            Some(PathBuf::from("C:/work/repo"))
        );
        assert_eq!(
            checked_out(list, "task/3-x"),
            Some(PathBuf::from("C:/data/p1/t3"))
        );
        assert_eq!(checked_out(list, "release"), None);
        assert_eq!(checked_out("", "main"), None);
    }

    #[test]
    fn a_kept_branch_keeps_the_name_of_the_task_branch() {
        assert_eq!(kept_name("task/12-add-x"), "kept/12-add-x");
        assert_eq!(kept_name("other"), "kept/other");
    }

    #[test]
    fn the_kept_question_has_a_recommended_keep_and_an_effect_per_option() {
        let task = Task {
            id: 9,
            title: "Add x".into(),
            ..Default::default()
        };
        let d = kept_decision(&task, "kept/9-add-x", "a.rs\nb.rs");
        assert_eq!(d.asked_by, KEPT_ASKER);
        assert_eq!(
            d.options
                .iter()
                .map(|o| (o.effect.as_str(), o.recommended))
                .collect::<Vec<_>>(),
            vec![("keep_work", true), ("drop_work", false)]
        );
        assert!(d.context.contains("kept/9-add-x") && d.context.contains("a.rs, b.rs"));
        assert!(d.context.contains("Why it is asked") && d.context.contains("What it improves"));
    }
}
