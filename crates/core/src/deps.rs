//! The JavaScript dependencies of a task's worktree: before any agent starts, every lockfile in it gets its own
//! install (`npm ci` for a `package-lock.json`, `pnpm install --frozen-lockfile` for a `pnpm-lock.yaml`), so the
//! builder can run the checks that need them. Each worktree has a real install of its own: never a link to another
//! working copy, and pnpm copies its files instead of hard-linking them to its shared store, so nothing a builder
//! changes there reaches another install. A folder whose `node_modules` already matches its lockfile is left as it
//! is. Nothing here fails a task: what could not be installed is reported, and the builder is told.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How deep below the worktree a lockfile is looked for (`ui/apps/panel` is three).
const DEPTH: usize = 4;
/// Folders never searched: installs, builds, Git and the read-only private notes.
const SKIP: &[&str] = &[".git", "node_modules", "target", "dist", "private"];
/// Written into `node_modules` after a good install: an exact copy of the lockfile it came from.
pub const MARK: &str = ".murmuria-lock";
/// An install that takes longer than this (a dead network, say) is stopped.
const TIMEOUT: Duration = Duration::from_secs(600);
/// Output lines quoted when an install fails.
const TAIL: usize = 10;

/// The package manager a lockfile belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Manager {
    Npm,
    Pnpm,
}

impl Manager {
    pub fn lockfile(self) -> &'static str {
        match self {
            Self::Npm => "package-lock.json",
            Self::Pnpm => "pnpm-lock.yaml",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
        }
    }

    /// The command as the history and the log name it.
    pub fn command(self) -> &'static str {
        match self {
            Self::Npm => "npm ci",
            Self::Pnpm => "pnpm install",
        }
    }

    /// The install exactly as the lockfile says, from the shared cache when it can.
    fn args(self) -> &'static [&'static str] {
        match self {
            Self::Npm => &["ci", "--prefer-offline", "--no-audit", "--no-fund"],
            Self::Pnpm => &[
                "install",
                "--frozen-lockfile",
                "--prefer-offline",
                // Real copies: a hard link to the store would let a builder's edit reach every other install.
                "--config.package-import-method=copy",
                // Without a terminal, pnpm would stop to ask before it replaces an install it did not make.
                "--config.confirm-modules-purge=false",
            ],
        }
    }
}

/// A folder with a lockfile next to its `package.json`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Package {
    pub dir: PathBuf,
    pub manager: Manager,
}

impl Package {
    fn lockfile(&self) -> PathBuf {
        self.dir.join(self.manager.lockfile())
    }
}

/// The package managers to install with; None where one was not found.
#[derive(Debug, Clone, Default)]
pub struct Tools {
    pub npm: Option<PathBuf>,
    pub pnpm: Option<PathBuf>,
}

impl Tools {
    /// The ones installed on this machine.
    pub fn find() -> Self {
        Self {
            npm: find_npm(),
            pnpm: find_pnpm(),
        }
    }

    fn get(&self, m: Manager) -> Option<&Path> {
        match m {
            Manager::Npm => self.npm.as_deref(),
            Manager::Pnpm => self.pnpm.as_deref(),
        }
        .filter(|p| p.is_file())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Installed,
    UpToDate,
    /// Why, ready for the task's history.
    Failed(String),
}

/// What happened in one folder, named relative to the worktree (`ui/apps/panel`, or `.` for the root).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub dir: String,
    pub manager: Manager,
    pub outcome: Outcome,
}

/// A folder relative to the worktree, with forward slashes; `.` for the worktree itself.
fn rel(root: &Path, dir: &Path) -> String {
    let r = dir
        .strip_prefix(root)
        .unwrap_or(dir)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");
    if r.is_empty() { ".".into() } else { r }
}

/// The folders under `root` that hold a lockfile next to a `package.json`, sorted; pnpm's when a folder has both.
/// `links` are paths relative to `root` (the project's linked paths) that are not searched. Links are never
/// followed.
pub fn find_lockfiles(root: &Path, links: &[&str]) -> Vec<Package> {
    fn visit(root: &Path, dir: &Path, depth: usize, links: &[&str], out: &mut Vec<Package>) {
        if dir.join("package.json").is_file()
            && let Some(manager) = [Manager::Pnpm, Manager::Npm]
                .into_iter()
                .find(|m| dir.join(m.lockfile()).is_file())
        {
            out.push(Package {
                dir: dir.to_path_buf(),
                manager,
            });
        }
        if depth >= DEPTH {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            // `file_type` does not follow links: a linked folder is not a directory here.
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if SKIP.contains(&name.as_str()) {
                continue;
            }
            let path = e.path();
            let r = rel(root, &path);
            if links
                .iter()
                .any(|l| l.replace('\\', "/").trim_matches('/') == r)
            {
                continue;
            }
            visit(root, &path, depth + 1, links, out);
        }
    }
    let mut out = Vec::new();
    visit(root, root, 0, links, &mut out);
    out.sort();
    out
}

/// Whether the package's `node_modules` came from its lockfile as it is now.
pub fn is_current(p: &Package) -> bool {
    match (
        std::fs::read(p.lockfile()),
        std::fs::read(p.dir.join("node_modules").join(MARK)),
    ) {
        (Ok(lock), Ok(mark)) => lock == mark,
        _ => false,
    }
}

/// Record that the package's `node_modules` matches its lockfile.
pub fn mark_current(p: &Package) -> std::io::Result<()> {
    std::fs::copy(p.lockfile(), p.dir.join("node_modules").join(MARK)).map(|_| ())
}

/// The first of `names` in `dirs`, after the PATH.
fn find_in(names: &[&str], extra: Vec<PathBuf>) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(extra);
    dirs.iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

/// Where npm is: MURMURIA_NPM, the PATH, or its usual install folders.
pub fn find_npm() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MURMURIA_NPM").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    if cfg!(windows) {
        let pf = std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
        find_in(&["npm.cmd"], vec![pf.join("nodejs")])
    } else {
        find_in(&["npm"], vec!["/usr/local/bin".into(), "/usr/bin".into()])
    }
}

/// Where pnpm is: MURMURIA_PNPM, the PATH, or its usual install folders.
pub fn find_pnpm() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MURMURIA_PNPM").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let mut extra = Vec::new();
    if cfg!(windows) {
        if let Some(app) = std::env::var_os("APPDATA") {
            extra.push(Path::new(&app).join("npm"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            extra.push(Path::new(&local).join("pnpm"));
        }
        find_in(&["pnpm.cmd", "pnpm.exe"], extra)
    } else {
        if let Some(home) = std::env::var_os("HOME") {
            extra.push(Path::new(&home).join(".local/share/pnpm"));
        }
        extra.push("/usr/local/bin".into());
        extra.push("/usr/bin".into());
        find_in(&["pnpm"], extra)
    }
}

fn stamp() -> String {
    jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%d %H:%M:%S")
        .to_string()
}

/// The last lines of what the log got from `from` on, without npm's pointer to its own debug log (a local path
/// that changes on every run).
fn tail(log: &Path, from: u64) -> String {
    let mut text = String::new();
    if let Ok(mut f) = std::fs::File::open(log) {
        let _ = f.seek(SeekFrom::Start(from));
        let mut bytes = Vec::new();
        let _ = f.read_to_end(&mut bytes);
        text = String::from_utf8_lossy(&bytes).into_owned();
    }
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty() && !l.contains("complete log of this run"))
        .collect();
    lines[lines.len().saturating_sub(TAIL)..].join("\n")
}

/// The install of `manager` with `exe` in `dir`, without a console window, its output added to `log` under a
/// header that names the folder by `name`. The shared package cache is used as it is.
pub async fn run_install(
    manager: Manager,
    exe: &Path,
    dir: &Path,
    name: &str,
    log: &Path,
) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|e| format!("cannot open the install log: {e}"))?;
    let _ = writeln!(file, "== {} in {name} at {} ==", manager.command(), stamp());
    let from = file.metadata().map(|m| m.len()).unwrap_or(0);
    let (out, err) = match (file.try_clone(), file.try_clone()) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return Err(format!("cannot open the install log: {e}")),
    };
    let step = crate::steps::step(format!("{} (in {name})", manager.command()));
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(manager.args())
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err)
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // no console window
    let status = match tokio::time::timeout(TIMEOUT, cmd.status()).await {
        Err(_) => {
            step.say("took too long");
            let _ = writeln!(file, "== stopped after {} s ==", TIMEOUT.as_secs());
            return Err(format!(
                "took longer than {} minutes and was stopped",
                TIMEOUT.as_secs() / 60
            ));
        }
        Ok(Err(e)) => {
            step.say(format!("cannot run: {e}"));
            return Err(format!("cannot run {}: {e}", manager.name()));
        }
        Ok(Ok(s)) => s,
    };
    if status.success() {
        return Ok(());
    }
    step.say(format!("failed with {status}"));
    let code = status
        .code()
        .map_or_else(|| "no exit code".to_owned(), |c| format!("exit code {c}"));
    let last = tail(log, from);
    Err(if last.is_empty() {
        code
    } else {
        format!("{code}\n{last}")
    })
}

/// Keep the `node_modules` folders in and under `dir` out of the task's commit: when the repository does not ignore
/// `dir/node_modules` already, a pattern goes into the repository's `info/exclude`, which is local and never
/// committed.
pub async fn ensure_ignored(wt: &Path, dir: &Path) -> Result<(), String> {
    let r = rel(wt, dir);
    let (path, line) = if r == "." {
        ("node_modules".to_owned(), "node_modules/".to_owned())
    } else {
        (
            format!("{r}/node_modules"),
            format!("/{r}/**/node_modules/"),
        )
    };
    // The folder must exist for a pattern such as `node_modules/` to match it.
    let _ = std::fs::create_dir_all(dir.join("node_modules"));
    if crate::pipeline::git(wt, &["check-ignore", "-q", &path])
        .await
        .is_ok()
    {
        return Ok(());
    }
    let exclude = crate::pipeline::git(wt, &["rev-parse", "--git-path", "info/exclude"]).await?;
    let exclude = PathBuf::from(exclude.trim());
    let exclude = if exclude.is_absolute() {
        exclude
    } else {
        wt.join(exclude)
    };
    let had = std::fs::read_to_string(&exclude).unwrap_or_default();
    if had.lines().any(|l| l.trim() == line) {
        return Ok(());
    }
    if let Some(parent) = exclude.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&exclude)
        .map_err(|e| format!("cannot write info/exclude: {e}"))?;
    let sep = if had.is_empty() || had.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    writeln!(f, "{sep}{line}").map_err(|e| format!("cannot write info/exclude: {e}"))
}

/// The log of a task's installs, in `logs`.
pub fn log_name(task: i64) -> String {
    format!("install-t{task}.log")
}

/// Install what every lockfile of the worktree needs, one folder after another; a failure in one does not stop the
/// others.
pub async fn install_all(
    wt: &Path,
    tools: &Tools,
    links: &[&str],
    logs: &Path,
    task: i64,
) -> Vec<Report> {
    let mut reports = Vec::new();
    for p in find_lockfiles(wt, links) {
        let name = rel(wt, &p.dir);
        let outcome = if is_current(&p) {
            Outcome::UpToDate
        } else if let Some(exe) = tools.get(p.manager) {
            install(wt, exe, &p, &name, logs, task).await
        } else {
            Outcome::Failed(format!(
                "{} was not found, so the dependencies of {name} were not installed",
                p.manager.name()
            ))
        };
        reports.push(Report {
            dir: name,
            manager: p.manager,
            outcome,
        });
    }
    reports
}

async fn install(
    wt: &Path,
    exe: &Path,
    p: &Package,
    name: &str,
    logs: &Path,
    task: i64,
) -> Outcome {
    let cmd = p.manager.command();
    if let Err(e) = ensure_ignored(wt, &p.dir).await {
        return Outcome::Failed(format!(
            "{cmd} was not run in {name}: node_modules could not be kept out of the commit ({e})"
        ));
    }
    // A failed install must never look current.
    let _ = std::fs::remove_file(p.dir.join("node_modules").join(MARK));
    let _ = std::fs::create_dir_all(logs);
    let log = logs.join(log_name(task));
    match run_install(p.manager, exe, &p.dir, name, &log).await {
        Ok(()) => match mark_current(p) {
            Ok(()) => Outcome::Installed,
            Err(e) => Outcome::Failed(format!(
                "{cmd} ran in {name}, but its node_modules could not be marked ({e})"
            )),
        },
        Err(why) => {
            let (head, rest) = why.split_once('\n').unwrap_or((&why, ""));
            let mut note = format!(
                "{cmd} failed in {name} ({head}); see logs/{}",
                log_name(task)
            );
            if !rest.is_empty() {
                note.push('\n');
                note.push_str(rest);
            }
            Outcome::Failed(note)
        }
    }
}

/// What the builder is told when an install failed; the folders and the reasons follow as the `deps_failed` data.
pub const DEPS_FAILED: &str = "The JavaScript dependencies of the folders in `deps_failed` could not be installed \
in this worktree (the reasons are in brackets there). Treat the checks that need them (such as tsc --noEmit -p ., \
vitest run and vite build in those folders or the packages under them) as unavailable: do not try to install \
anything yourself, and say in your summary that they were not run.";

/// What the task's history gets, as (kind, note), and what the builder's `deps_failed` data is, if anything: the
/// folders and why, «ui/apps/panel (npm was not found)». A folder already up to date says nothing.
pub fn notes(reports: &[Report]) -> (Vec<(&'static str, String)>, Option<String>) {
    let mut history = Vec::new();
    let mut failed: Vec<(&str, &str)> = Vec::new();
    for r in reports {
        match &r.outcome {
            Outcome::Installed => history.push((
                "deps",
                format!("installed {} ({})", r.dir, r.manager.command()),
            )),
            Outcome::UpToDate => {}
            Outcome::Failed(why) => {
                history.push(("deps_failed", why.clone()));
                failed.push((&r.dir, why.lines().next().unwrap_or_default()));
            }
        }
    }
    let prompt = (!failed.is_empty()).then(|| {
        let dirs = failed
            .iter()
            .map(|(d, _)| *d)
            .collect::<Vec<_>>()
            .join(", ");
        let why = failed
            .iter()
            .map(|(_, w)| *w)
            .collect::<Vec<_>>()
            .join("; ");
        format!("{dirs} ({why})")
    });
    (history, prompt)
}

#[cfg(test)]
pub(crate) mod testing {
    use std::path::{Path, PathBuf};

    /// A stand-in for a package manager in `dir` that adds a line to `dir/runs.txt` each time it runs, makes
    /// `node_modules` in the folder it runs in, says something and exits with `code`.
    pub(crate) fn fake_npm(dir: &Path, code: i32) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        #[cfg(windows)]
        {
            let p = dir.join("npm.cmd");
            std::fs::write(
                &p,
                format!(
                    "@echo off\r\necho ran>> \"%~dp0runs.txt\"\r\nif not exist node_modules mkdir node_modules\r\n\
                     echo fake npm says hello\r\nexit /b {code}\r\n"
                ),
            )
            .unwrap();
            p
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            let p = dir.join("npm");
            std::fs::write(
                &p,
                format!(
                    "#!/bin/sh\necho ran >> \"$(dirname \"$0\")/runs.txt\"\nmkdir -p node_modules\n\
                     echo fake npm says hello\nexit {code}\n"
                ),
            )
            .unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        }
    }

    /// How many times the fake package manager in `dir` ran.
    pub(crate) fn runs(dir: &Path) -> usize {
        std::fs::read_to_string(dir.join("runs.txt"))
            .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count())
            .unwrap_or(0)
    }

    /// A package with `lockfile` holding `lock` in `root/rel`.
    pub(crate) fn package_with(root: &Path, rel: &str, lockfile: &str, lock: &str) {
        let d = root.join(rel);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("package.json"), "{}").unwrap();
        std::fs::write(d.join(lockfile), lock).unwrap();
    }

    /// An npm package with a lockfile in `root/rel`.
    pub(crate) fn package(root: &Path, rel: &str, lock: &str) {
        package_with(root, rel, "package-lock.json", lock);
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn base(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("murmuria-deps-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git");
        assert!(out.status.success(), "git {args:?}");
    }

    fn repo(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-q", "-b", "main"]);
    }

    fn exclude(dir: &Path) -> String {
        std::fs::read_to_string(dir.join(".git").join("info").join("exclude")).unwrap_or_default()
    }

    fn npm_only(npm: &Path) -> Tools {
        Tools {
            npm: Some(npm.to_path_buf()),
            pnpm: None,
        }
    }

    #[test]
    fn lockfiles_are_found_where_a_package_is() {
        let d = base("find");
        package(&d, "ui/apps/panel", "{}");
        package(&d, "tools", "{}");
        // A pnpm workspace: its root has the lockfile, its packages only a package.json.
        package_with(&d, "web", "pnpm-lock.yaml", "lockfileVersion: '9.0'");
        std::fs::create_dir_all(d.join("web/apps/site")).unwrap();
        std::fs::write(d.join("web/apps/site/package.json"), "{}").unwrap();
        // Both lockfiles: pnpm's counts.
        package(&d, "both", "{}");
        std::fs::write(d.join("both/pnpm-lock.yaml"), "").unwrap();
        // Installs, private notes, linked paths and too deep: not searched.
        package(&d, "ui/apps/panel/node_modules/dep", "{}");
        package(&d, "private/app", "{}");
        package(&d, "notes/app", "{}");
        package(&d, "a/b/c/d/e", "{}");
        // A lockfile without its package.json does not count.
        std::fs::create_dir_all(d.join("stray")).unwrap();
        std::fs::write(d.join("stray").join("package-lock.json"), "{}").unwrap();

        let found: Vec<(String, Manager)> = find_lockfiles(&d, &["notes/"])
            .iter()
            .map(|p| (rel(&d, &p.dir), p.manager))
            .collect();
        assert_eq!(
            found,
            vec![
                ("both".into(), Manager::Pnpm),
                ("tools".into(), Manager::Npm),
                ("ui/apps/panel".into(), Manager::Npm),
                ("web".into(), Manager::Pnpm),
            ]
        );
        package(&d, ".", "{}");
        assert_eq!(find_lockfiles(&d, &[])[0].dir, d);
        assert_eq!(rel(&d, &d), ".");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn node_modules_is_current_only_with_the_same_lockfile() {
        let d = base("current");
        package(&d, "p", "{\"v\":1}");
        let p = Package {
            dir: d.join("p"),
            manager: Manager::Npm,
        };
        assert!(!is_current(&p));
        std::fs::create_dir_all(p.dir.join("node_modules")).unwrap();
        assert!(!is_current(&p), "no mark");
        mark_current(&p).unwrap();
        assert!(is_current(&p));
        std::fs::write(p.dir.join("package-lock.json"), "{\"v\":2}").unwrap();
        assert!(!is_current(&p), "the lockfile changed");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn an_install_is_skipped_while_the_lockfile_stays_the_same() {
        let d = base("skip");
        let (wt, bin, logs) = (d.join("wt"), d.join("bin"), d.join("logs"));
        repo(&wt);
        package(&wt, "ui/apps/panel", "{}");
        let tools = npm_only(&fake_npm(&bin, 0));

        let r = install_all(&wt, &tools, &[], &logs, 7).await;
        assert_eq!(
            r,
            vec![Report {
                dir: "ui/apps/panel".into(),
                manager: Manager::Npm,
                outcome: Outcome::Installed
            }]
        );
        assert_eq!(runs(&bin), 1);
        assert_eq!(
            notes(&r).0,
            vec![("deps", "installed ui/apps/panel (npm ci)".to_owned())]
        );
        let panel = wt.join("ui/apps/panel");
        assert!(panel.join("node_modules").join(MARK).is_file());
        let log = std::fs::read_to_string(logs.join("install-t7.log")).unwrap();
        assert!(
            log.contains("== npm ci in ui/apps/panel at ") && log.contains("fake npm says hello")
        );
        assert!(
            !log.contains(&wt.to_string_lossy().to_string()),
            "no local path in the header"
        );

        // Again, unchanged: nothing runs.
        let r = install_all(&wt, &tools, &[], &logs, 7).await;
        assert_eq!(r[0].outcome, Outcome::UpToDate);
        assert_eq!(runs(&bin), 1);
        assert_eq!(notes(&r), (vec![], None));

        // A new lockfile installs again.
        std::fs::write(panel.join("package-lock.json"), "{\"v\":2}").unwrap();
        let r = install_all(&wt, &tools, &[], &logs, 7).await;
        assert_eq!(r[0].outcome, Outcome::Installed);
        assert_eq!(runs(&bin), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn a_pnpm_workspace_is_installed_with_pnpm() {
        let d = base("pnpm");
        let (wt, npm_bin, pnpm_bin, logs) =
            (d.join("wt"), d.join("npm"), d.join("pnpm"), d.join("logs"));
        repo(&wt);
        package_with(&wt, "ui", "pnpm-lock.yaml", "lockfileVersion: '9.0'");
        let tools = Tools {
            npm: Some(fake_npm(&npm_bin, 0)),
            pnpm: Some(fake_npm(&pnpm_bin, 0)),
        };
        let r = install_all(&wt, &tools, &[], &logs, 2).await;
        assert_eq!(r[0].outcome, Outcome::Installed);
        assert_eq!((runs(&pnpm_bin), runs(&npm_bin)), (1, 0));
        assert!(wt.join("ui/node_modules").join(MARK).is_file());
        let log = std::fs::read_to_string(logs.join("install-t2.log")).unwrap();
        assert!(log.contains("== pnpm install in ui at "));
        // Its packages' installs are kept out of the commit too.
        assert!(exclude(&wt).lines().any(|l| l == "/ui/**/node_modules/"));

        install_all(&wt, &tools, &[], &logs, 2).await;
        assert_eq!(runs(&pnpm_bin), 1, "up to date");

        // Without pnpm, npm is not tried in its place.
        std::fs::write(wt.join("ui/pnpm-lock.yaml"), "lockfileVersion: '9.1'").unwrap();
        let r = install_all(&wt, &npm_only(&fake_npm(&npm_bin, 0)), &[], &logs, 2).await;
        assert_eq!(
            r[0].outcome,
            Outcome::Failed(
                "pnpm was not found, so the dependencies of ui were not installed".into()
            )
        );
        assert_eq!(runs(&npm_bin), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn a_failed_install_is_reported_and_tried_again() {
        let d = base("fail");
        let (wt, bin, logs) = (d.join("wt"), d.join("bin"), d.join("logs"));
        repo(&wt);
        package(&wt, "ui/apps/panel", "{}");
        package(&wt, "tools", "{}");
        let tools = npm_only(&fake_npm(&bin, 1));

        let r = install_all(&wt, &tools, &[], &logs, 3).await;
        assert_eq!(r.len(), 2, "one failure does not stop the others");
        assert_eq!(runs(&bin), 2);
        let Outcome::Failed(why) = &r[1].outcome else {
            panic!("{r:?}")
        };
        assert!(
            why.starts_with(
                "npm ci failed in ui/apps/panel (exit code 1); see logs/install-t3.log"
            ),
            "{why}"
        );
        assert!(why.contains("fake npm says hello"), "the last lines: {why}");
        assert!(!wt.join("ui/apps/panel/node_modules").join(MARK).exists());

        let (history, prompt) = notes(&r);
        assert_eq!(history.len(), 2);
        assert!(history.iter().all(|(k, _)| *k == "deps_failed"));
        let prompt = prompt.unwrap();
        assert!(prompt.starts_with("tools, ui/apps/panel (") && prompt.contains("exit code 1"));
        assert!(DEPS_FAILED.contains("as unavailable") && DEPS_FAILED.contains("vitest run"));
        assert!(!prompt.contains("fake npm says hello"), "only the reason");

        install_all(&wt, &tools, &[], &logs, 3).await;
        assert_eq!(runs(&bin), 4, "tried again");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn a_missing_npm_is_reported() {
        let d = base("none");
        let logs = d.join("logs");
        package(&d, "ui/apps/panel", "{}");
        let gone = Tools {
            npm: Some(d.join("no-such-npm")),
            pnpm: None,
        };
        let r = install_all(&d, &gone, &[], &logs, 1).await;
        let Outcome::Failed(why) = &r[0].outcome else {
            panic!("{r:?}")
        };
        assert!(why.starts_with("npm was not found"));
        let (history, prompt) = notes(&r);
        assert_eq!(history[0].0, "deps_failed");
        assert!(prompt.unwrap().contains("npm was not found"));
        assert!(!d.join("ui/apps/panel/node_modules").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn node_modules_is_kept_out_of_the_commit() {
        let d = base("ignore");
        let (a, b) = (d.join("a"), d.join("b"));
        repo(&a);
        package(&a, "ui/apps/panel", "{}");
        let before = exclude(&a);
        ensure_ignored(&a, &a.join("ui/apps/panel")).await.unwrap();
        let after = exclude(&a);
        assert!(after.starts_with(&before));
        assert!(
            after
                .lines()
                .any(|l| l == "/ui/apps/panel/**/node_modules/")
        );
        // Git now ignores it, nested ones too.
        std::fs::create_dir_all(a.join("ui/apps/panel/sub/node_modules")).unwrap();
        for p in [
            "ui/apps/panel/node_modules",
            "ui/apps/panel/sub/node_modules",
        ] {
            git(&a, &["check-ignore", "-q", p]);
        }
        // Once only.
        ensure_ignored(&a, &a.join("ui/apps/panel")).await.unwrap();
        assert_eq!(exclude(&a), after);

        // A repository that ignores it already is left as it is.
        repo(&b);
        std::fs::write(b.join(".gitignore"), "node_modules/\n").unwrap();
        package(&b, "ui/apps/panel", "{}");
        let before = exclude(&b);
        ensure_ignored(&b, &b.join("ui/apps/panel")).await.unwrap();
        assert_eq!(exclude(&b), before);
        let _ = std::fs::remove_dir_all(&d);
    }
}
