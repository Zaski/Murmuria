//! Murmuria puts its own new versions to work. When the project Murmuria runs from (its own repository) has new code on
//! its base branch, the new version is built apart at low priority, tried on a copy of the database, and put in place
//! at the first moment no agent works: the scheduler starts nothing more, the work under way ends, the core leaves
//! with [`murmuria_platform::UPDATE_READY`] and the guardian swaps the files, starts the new version and puts the
//! previous one back when it does not stay up ([`murmuria_platform::update`]). A version that fails is kept out until
//! the code changes again, and the owner is told once.
//!
//! An installed copy, which runs from no project's folder, never does any of this, nor does a core whose guardian
//! cannot swap versions.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use murmuria_platform::update::{CAN_SWAP, COMMIT, Failure, Update};
use murmuria_supervisor::resources::GIB;

use crate::api::{AppState, Store};
use crate::checks::{self, Check};
use crate::db::Project;
use crate::pipeline::{git, project_notice};
use crate::steps;

/// How often the base branch is looked at.
const LOOK: Duration = Duration::from_secs(60);
/// How often it is checked whether the work under way has ended, and for how many looks in a row it must have.
const QUIET: Duration = Duration::from_secs(3);
const QUIET_LOOKS: u32 = 3;
/// How long the new core may take to open the copy of the database.
const TRIAL: Duration = Duration::from_secs(120);
/// What must be free on the disk for a build.
const SPARE: u64 = 10 * GIB;
/// The argument that makes the core only open its data folder and end ([`crate::self_update`]'s trial).
pub const TRY: &str = "--try";
/// What the programs and the panel are built from: a change anywhere else needs no new version.
const CODE: [&str; 5] = ["crates", "ui", "Cargo.toml", "Cargo.lock", ".cargo"];

/// The last commit that changed the code, and when it was made.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Code {
    commit: String,
    at: SystemTime,
}

/// Look for new versions for as long as the core runs. `leave` is told when one is ready and nothing works.
pub fn spawn<S: Store>(st: AppState<S>, leave: Arc<tokio::sync::Notify>) {
    if std::env::var_os(CAN_SWAP).is_none() {
        return;
    }
    let Some(update) = Update::here() else {
        return;
    };
    tokio::spawn(async move {
        // One that did not stay up: the guardian put this version back.
        if let Some(project) = own_project(&st, update.home()).await {
            tell_failure(&st, &project, &update).await;
        }
        loop {
            if let Some(project) = own_project(&st, update.home()).await
                && make_ready(&st, &project, &update).await
            {
                drain(&st).await;
                leave.notify_one();
                return;
            }
            tokio::time::sleep(LOOK).await;
        }
    });
}

/// The project whose folder the programs run from.
async fn own_project<S: Store>(st: &AppState<S>, home: &Path) -> Option<Project> {
    let home = home.canonicalize().ok()?;
    let projects = st.store.projects().await.ok()?;
    projects.into_iter().find(|p| {
        let folder = p.folder.as_deref().filter(|f| !f.trim().is_empty());
        folder
            .and_then(|f| Path::new(f).canonicalize().ok())
            .is_some_and(|f| home.starts_with(f))
    })
}

/// Whether a project is Murmuria's own: what is finished in it can be seen in the panel itself.
pub async fn is_own<S: Store>(st: &AppState<S>, project: i64) -> bool {
    match Update::here() {
        Some(u) => own_project(st, u.home())
            .await
            .is_some_and(|p| p.id == project),
        None => false,
    }
}

/// Tell the owner, once per version, that one did not make it and Murmuria goes on with the one it had.
async fn tell_failure<S: Store>(st: &AppState<S>, project: &Project, update: &Update) {
    let Some((commit, why)) = update.failed() else {
        return;
    };
    let short: String = commit.chars().take(7).collect();
    let body = format!("update_failed|{}|{short}", why.as_str());
    project_notice(st, project.id, "update_failed", body.clone(), body).await;
}

/// The last commit of `base` that changed the code.
async fn newest(folder: &Path, base: &str) -> Option<Code> {
    let tip = format!("refs/heads/{base}");
    let mut args = vec!["log", "-1", "--format=%H %ct", tip.as_str(), "--"];
    args.extend(CODE);
    let line = git(folder, &args).await.ok()?;
    let (commit, at) = line.split_once(' ')?;
    Some(Code {
        commit: commit.to_owned(),
        at: SystemTime::UNIX_EPOCH + Duration::from_secs(at.parse().ok()?),
    })
}

/// The commit the running programs come from, when a swap put them there. Programs built by hand since are newer than
/// the note beside them, and nothing says what they come from.
fn running(home: &Path) -> (Option<String>, SystemTime) {
    let time = |p: PathBuf| p.metadata().and_then(|m| m.modified()).ok();
    let built = time(home.join(program("murmuria-core"))).unwrap_or(SystemTime::UNIX_EPOCH);
    let note = home.join(COMMIT);
    let commit = time(note.clone())
        .filter(|t| *t >= built)
        .and_then(|_| std::fs::read_to_string(note).ok());
    (commit.map(|c| c.trim().to_owned()), built)
}

/// Whether `code` is newer than what runs: another commit, or, when nothing says which one runs, one made after the
/// programs were built.
fn is_new(code: &Code, running: &(Option<String>, SystemTime)) -> bool {
    match running {
        (Some(commit), _) => *commit != code.commit,
        (None, built) => code.at > *built,
    }
}

fn program(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// Whether a new version is built, tried and waiting to be put in place.
async fn make_ready<S: Store>(st: &AppState<S>, project: &Project, update: &Update) -> bool {
    let folder = PathBuf::from(project.folder.clone().unwrap_or_default());
    let base = crate::integrate::config_of(st, project.id).await.base;
    let Some(code) = newest(&folder, &base).await else {
        return false;
    };
    if !is_new(&code, &running(update.home()))
        || update.failed().is_some_and(|(c, _)| c == code.commit)
    {
        return false;
    }
    if update.ready().as_deref() == Some(code.commit.as_str()) {
        return true;
    }
    // Building waits for room like the tasks that build.
    let free = murmuria_platform::free_space(&update.dir());
    if !st.pipeline.memory.room(crate::db::now_ms()) || free.is_some_and(|f| f < SPARE) {
        steps::note("a new version of Murmuria waits for memory or disk to be built");
        return false;
    }
    let step = steps::step(format!("new version of Murmuria ({})", code.commit));
    let log = murmuria_platform::data_dir()
        .join("logs")
        .join("self-update.log");
    let failed = match build(&folder, update, &code.commit, &log).await {
        Err(e) => Some((Failure::Build, e)),
        Ok(()) => match try_it(st, update).await {
            Err(e) => Some((Failure::Trial, e)),
            Ok(()) => update
                .mark_ready()
                .err()
                .map(|e| (Failure::Build, e.to_string())),
        },
    };
    let Some((why, detail)) = failed else {
        step.say("built and tried");
        return true;
    };
    step.say(format!("failed ({}): {detail}", why.as_str()));
    // The guardian ends a heavy build when memory runs short: that says nothing about the version, so it is tried again.
    if st.pipeline.memory.was_short(crate::db::now_ms()) {
        return false;
    }
    update.fail(&code.commit, why);
    tell_failure(st, project, update).await;
    false
}

/// Build the commit in a working copy of its own and stage what it gives: the owner's folder may hold work in progress.
async fn build(folder: &Path, update: &Update, commit: &str, log: &Path) -> Result<(), String> {
    let (src, target) = (update.dir().join("src"), update.dir().join("build"));
    let io = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(update.dir()).map_err(io)?;
    let _ = std::fs::remove_file(log); // One build's worth is enough.
    if git(
        &src,
        &["checkout", "--quiet", "--force", "--detach", commit],
    )
    .await
    .is_err()
    {
        crate::pipeline::folders::take_down(Some(folder), &src)
            .await
            .map_err(io)?;
        let path = src.to_string_lossy().into_owned();
        git(
            folder,
            &["worktree", "add", "--force", "--detach", &path, commit],
        )
        .await?;
    }
    let tools = crate::deps::Tools::find();
    let logs = log.parent().unwrap_or(log);
    for report in crate::deps::install_all(&src, &tools, &[], logs, 0).await {
        if let crate::deps::Outcome::Failed(why) = report.outcome {
            return Err(format!("{}: {why}", report.dir));
        }
    }
    // Half of the processor at most, so the computer stays usable.
    let jobs = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).max(1));
    let steps = [
        (
            "ui/apps/panel",
            "vite build --outDir ../../../../panel --emptyOutDir".to_owned(),
        ),
        (
            "",
            format!(
                "cargo build --release --locked -p murmuria-core -p murmuria-guardian -j {jobs}"
            ),
        ),
    ];
    for (dir, run) in steps {
        let check = Check {
            dir: dir.to_owned(),
            run,
        };
        checks::run_one(&check, &src, &target, log).await?;
    }
    stage(
        update,
        &target.join("release"),
        &update.dir().join("panel"),
        commit,
    )
    .map_err(io)
}

/// Lay out the new version as the guardian expects it. A guardian that did not change is left out: the running one
/// keeps its file.
fn stage(update: &Update, built: &Path, panel: &Path, commit: &str) -> std::io::Result<()> {
    let staged = update.staged();
    if staged.exists() {
        std::fs::remove_dir_all(&staged)?;
    }
    std::fs::create_dir_all(&staged)?;
    let (core, guardian) = (program("murmuria-core"), program("murmuria-guardian"));
    std::fs::copy(built.join(&core), staged.join(&core))?;
    let new = std::fs::read(built.join(&guardian))?;
    if std::fs::read(update.home().join(&guardian)).ok().as_ref() != Some(&new) {
        std::fs::copy(built.join(&guardian), staged.join(&guardian))?;
    }
    std::fs::rename(panel, staged.join("ui"))?;
    // Last, so it is never older than the programs beside it.
    std::fs::write(staged.join(COMMIT), commit)
}

/// The staged core opens a copy of the database, with its migrations, finds its panel and ends. It calls no agent and
/// touches nothing of the owner's.
async fn try_it<S: Store>(st: &AppState<S>, update: &Update) -> Result<(), String> {
    let data = update.dir().join("trial");
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
    let copy = data.join("murmuria.db");
    st.store
        .copy_database(&copy)
        .await
        .map_err(|e| e.to_string())?;
    let tried = try_core(&update.staged().join(program("murmuria-core")), &data).await;
    let _ = std::fs::remove_dir_all(&data);
    tried
}

async fn try_core(core: &Path, data: &Path) -> Result<(), String> {
    let mut cmd = tokio::process::Command::new(core);
    cmd.arg(TRY)
        .env("MURMURIA_DATA", data)
        .env_remove("MURMURIA_UI")
        .env_remove("MURMURIA_PORT")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // no console window
    match tokio::time::timeout(TRIAL, cmd.output()).await {
        Err(_) => Err("it did not start in time".to_owned()),
        Ok(Err(e)) => Err(format!("it cannot be started: {e}")),
        Ok(Ok(out)) if out.status.success() => Ok(()),
        Ok(Ok(out)) => {
            let said = String::from_utf8_lossy(&out.stderr);
            Err(format!("{}: {}", out.status, said.trim()))
        }
    }
}

/// Nothing new starts, and what works now ends on its own.
async fn drain<S: Store>(st: &AppState<S>) {
    let _step = steps::step("waiting for the work under way before the new version");
    st.pipeline.stop_claiming();
    // The panel says why nothing new starts meanwhile.
    st.emit("usage", 0, serde_json::json!({}));
    let mut quiet = 0;
    while quiet < QUIET_LOOKS {
        tokio::time::sleep(QUIET).await;
        let calls = st.pipeline.procs.lock().map_or(0, |p| p.len());
        quiet = if calls == 0 && st.pipeline.count() == 0 {
            quiet + 1
        } else {
            0
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("murmuria-self-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn code(commit: &str, at: u64) -> Code {
        Code {
            commit: commit.into(),
            at: SystemTime::UNIX_EPOCH + Duration::from_secs(at),
        }
    }

    #[test]
    fn a_version_is_new_by_its_commit_or_by_its_date() {
        let built = |s| SystemTime::UNIX_EPOCH + Duration::from_secs(s);
        assert!(!is_new(&code("a", 9), &(Some("a".into()), built(5))));
        assert!(is_new(&code("b", 1), &(Some("a".into()), built(5))));
        assert!(is_new(&code("b", 9), &(None, built(5))));
        assert!(
            !is_new(&code("b", 4), &(None, built(5))),
            "built by hand after it"
        );
    }

    #[test]
    fn what_is_staged_is_whole_and_says_its_commit() {
        let root = temp("stage");
        let update = Update::new(root.join("target").join("release"), root.join("data"));
        let (built, panel) = (
            update.dir().join("build").join("release"),
            update.dir().join("panel"),
        );
        for dir in [update.home(), &built, &panel] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let (core, guardian) = (program("murmuria-core"), program("murmuria-guardian"));
        std::fs::write(built.join(&core), "new").unwrap();
        std::fs::write(built.join(&guardian), "same").unwrap();
        std::fs::write(update.home().join(&guardian), "same").unwrap();
        std::fs::write(panel.join("index.html"), "panel").unwrap();
        stage(&update, &built, &panel, "abc").unwrap();
        let staged = update.staged();
        assert!(staged.join(&core).is_file() && staged.join("ui").join("index.html").is_file());
        assert!(!staged.join(&guardian).exists(), "the same guardian stays");
        assert!(update.ready().is_none(), "not before it is tried");
        update.mark_ready().unwrap();
        update.apply().unwrap();
        assert_eq!(running(update.home()).0.as_deref(), Some("abc"));
        // A build by hand later: the note says nothing about it.
        let later = SystemTime::now() + Duration::from_secs(60);
        let file = std::fs::File::options()
            .write(true)
            .open(update.home().join(&core))
            .unwrap();
        file.set_modified(later).unwrap();
        drop(file);
        assert_eq!(running(update.home()), (None, later));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn only_a_change_in_the_code_is_a_new_version() {
        let repo = temp("newest");
        let run = async |args: &[&str]| git(&repo, args).await.unwrap();
        run(&["init", "-q", "-b", "main"]).await;
        run(&["config", "user.name", "t"]).await;
        run(&["config", "user.email", "t@example.com"]).await;
        std::fs::create_dir_all(repo.join("crates")).unwrap();
        std::fs::write(repo.join("crates").join("a.rs"), "a").unwrap();
        run(&["add", "-A"]).await;
        run(&["commit", "-q", "-m", "code"]).await;
        let first = run(&["rev-parse", "HEAD"]).await;
        std::fs::write(repo.join("README.md"), "text").unwrap();
        run(&["add", "-A"]).await;
        run(&["commit", "-q", "-m", "text"]).await;
        assert_eq!(newest(&repo, "main").await.unwrap().commit, first);
        assert!(newest(&repo, "other").await.is_none());
        std::fs::remove_dir_all(repo).unwrap();
    }

    #[tokio::test]
    async fn a_core_that_does_not_open_its_data_does_not_pass_the_trial() {
        let dir = temp("trial");
        let missing = try_core(&dir.join("none"), &dir).await;
        assert!(missing.unwrap_err().contains("cannot be started"));
        // Any program that ends badly with that argument.
        let git = checks::resolve(&dir, "git").unwrap();
        assert!(try_core(&git, &dir).await.is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
