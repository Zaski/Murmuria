//! Putting a new build of Murmuria in the place of the running one (record 0003), as plain moves of files so it can be
//! tested without a window. The core builds and tries the new version, leaves it in `staged` and ends with
//! [`UPDATE_READY`](crate::UPDATE_READY); the guardian, with no core running, moves it into place, starts it, and puts
//! the previous version and its database back when the new one does not stay up.
//!
//! Everything lives in `self-update`, next to the folder the programs run from (`target/release` in development), so
//! every move stays on one disk:
//!
//! - `staged`: the new programs, the panel (`ui`) and the commit they come from; whole once `ready` is there.
//! - `previous`: what each of them replaced, the database as it was (`data`), the list of what was moved (`moved`,
//!   with a `+` before what had nothing to replace) and, until the new version has proved itself, the mark `trying`.
//! - `failed`: the last commit that did not make it, and why: it is not tried again.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The commit a build comes from, next to its programs.
pub const COMMIT: &str = "commit";
/// The variable a guardian that can swap versions sets for its core.
pub const CAN_SWAP: &str = "MURMURIA_CAN_SWAP";
/// The database and what SQLite may keep beside it.
const DATABASE: [&str; 3] = ["murmuria.db", "murmuria.db-wal", "murmuria.db-shm"];

/// Why a version did not make it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// It did not build.
    Build,
    /// It built, but did not open a copy of the database.
    Trial,
    /// It was put in place and did not stay up, so the previous one came back.
    Start,
}

impl Failure {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Trial => "trial",
            Self::Start => "start",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        [Self::Build, Self::Trial, Self::Start]
            .into_iter()
            .find(|f| f.as_str() == s)
    }
}

/// Where the programs run from and where the data is.
#[derive(Debug, Clone)]
pub struct Update {
    home: PathBuf,
    data: PathBuf,
}

/// Move a file or folder over whatever is there. The program that just ended, or an antivirus, may hold a file for a
/// moment more: it is tried for five seconds.
fn put(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut left = 20;
    loop {
        match remove(to).and_then(|()| fs::rename(from, to)) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound || left == 0 => return Err(e),
            Err(_) => {
                left -= 1;
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    }
}

fn remove(path: &Path) -> io::Result<()> {
    let gone = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match gone {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

impl Update {
    /// `home`: the folder the programs run from. `data`: Murmuria's data folder.
    pub fn new(home: PathBuf, data: PathBuf) -> Self {
        Self { home, data }
    }

    /// The same for the program that asks; None when it cannot tell where it runs from.
    pub fn here() -> Option<Self> {
        let home = std::env::current_exe().ok()?.parent()?.to_path_buf();
        Some(Self::new(home, crate::data_dir()))
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn dir(&self) -> PathBuf {
        self.home.parent().unwrap_or(&self.home).join("self-update")
    }

    pub fn staged(&self) -> PathBuf {
        self.dir().join("staged")
    }

    fn previous(&self) -> PathBuf {
        self.dir().join("previous")
    }

    /// The commit of the version waiting to be put in place.
    pub fn ready(&self) -> Option<String> {
        self.staged().join("ready").is_file().then_some(())?;
        let commit = fs::read_to_string(self.staged().join(COMMIT)).ok()?;
        Some(commit.trim().to_owned())
    }

    /// The staged version is whole and works: it can be put in place.
    pub fn mark_ready(&self) -> io::Result<()> {
        fs::write(self.staged().join("ready"), "")
    }

    /// The last version that did not make it: its commit and why.
    pub fn failed(&self) -> Option<(String, Failure)> {
        let text = fs::read_to_string(self.dir().join("failed")).ok()?;
        let (commit, why) = text.trim().split_once(' ')?;
        Some((commit.to_owned(), Failure::parse(why)?))
    }

    /// Keep that `commit` did not make it, and drop what is staged.
    pub fn fail(&self, commit: &str, why: Failure) {
        let _ = fs::create_dir_all(self.dir());
        let _ = fs::write(
            self.dir().join("failed"),
            format!("{commit} {}", why.as_str()),
        );
        let _ = remove(&self.staged());
    }

    /// Whether the version in place still has to prove itself.
    pub fn trying(&self) -> bool {
        self.previous().join("trying").is_file()
    }

    /// The version in place works: from now on, if it dies it is only started again.
    pub fn proved(&self) {
        let _ = remove(&self.previous().join("trying"));
    }

    /// Put the staged version in place. The core must not be running. When something cannot be moved, what was moved
    /// goes back and the previous version is whole again.
    pub fn apply(&self) -> io::Result<()> {
        if self.ready().is_none() {
            return Err(io::Error::new(ErrorKind::NotFound, "nothing is ready"));
        }
        self.clear_previous()?;
        for name in DATABASE {
            let file = self.data.join(name);
            if file.is_file() {
                fs::copy(&file, self.previous().join("data").join(name))?;
            }
        }
        let _ = remove(&self.staged().join("ready"));
        fs::write(self.previous().join("trying"), "")?;
        let mut names: Vec<_> = fs::read_dir(self.staged())?
            .filter_map(|e| Some(e.ok()?.file_name().to_string_lossy().into_owned()))
            .collect();
        names.sort();
        let mut moved = String::new();
        for name in names {
            let there = self.home.join(&name);
            let replaces = there.exists();
            // Written first: a move cut in the middle is undone too.
            moved.push_str(if replaces { "" } else { "+" });
            moved.push_str(&name);
            moved.push('\n');
            let done = fs::write(self.previous().join("moved"), &moved).and_then(|()| {
                if replaces {
                    put(&there, &self.previous().join(&name))?;
                }
                put(&self.staged().join(&name), &there)
            });
            if let Err(e) = done {
                self.undo()?;
                return Err(e);
            }
        }
        let _ = remove(&self.staged());
        Ok(())
    }

    /// Put the previous version back, with its database. The core must not be running.
    pub fn undo(&self) -> io::Result<()> {
        let previous = self.previous();
        let moved = fs::read_to_string(previous.join("moved")).unwrap_or_default();
        for name in moved.lines().rev() {
            if let Some(new) = name.strip_prefix('+') {
                remove(&self.home.join(new))?;
            } else if previous.join(name).exists() {
                put(&previous.join(name), &self.home.join(name))?;
            }
        }
        if previous.join("data").join(DATABASE[0]).is_file() {
            for name in DATABASE {
                let (copy, file) = (previous.join("data").join(name), self.data.join(name));
                remove(&file)?;
                if copy.is_file() {
                    fs::copy(&copy, &file)?;
                }
            }
        }
        let _ = remove(&previous.join("moved"));
        self.proved();
        Ok(())
    }

    /// Empty `previous`. The guardian may still be running from the file an earlier swap left there: a running
    /// program cannot be deleted on Windows, only moved, so it waits in `in-use` for a later swap.
    fn clear_previous(&self) -> io::Result<()> {
        let (previous, in_use) = (self.previous(), self.dir().join("in-use"));
        let _ = remove(&in_use);
        if remove(&previous).is_err() {
            fs::create_dir_all(&in_use)?;
            let now = std::time::UNIX_EPOCH
                .elapsed()
                .unwrap_or_default()
                .as_millis();
            for (n, entry) in fs::read_dir(&previous)?.flatten().enumerate() {
                fs::rename(entry.path(), in_use.join(format!("{now}-{n}")))?;
            }
        }
        fs::create_dir_all(previous.join("data"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Programs and data of a version called `old`, and a staged one called `new`.
    fn setup(name: &str) -> Update {
        let root =
            std::env::temp_dir().join(format!("murmuria-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let u = Update::new(root.join("release"), root.join("data"));
        for dir in [u.home.clone(), u.data.clone(), u.staged().join("ui")] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(u.home.join("murmuria-core"), "old").unwrap();
        fs::write(u.home.join("other"), "old").unwrap();
        fs::write(u.data.join("murmuria.db"), "old").unwrap();
        fs::write(u.staged().join("murmuria-core"), "new").unwrap();
        fs::write(u.staged().join("ui").join("index.html"), "new").unwrap();
        fs::write(u.staged().join(COMMIT), "abc\n").unwrap();
        u
    }

    fn read(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap_or_else(|_| "none".into())
    }

    fn end(u: &Update) {
        fs::remove_dir_all(u.home.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_a_whole_version_is_put_in_place() {
        let u = setup("ready");
        assert!(u.ready().is_none() && u.apply().is_err());
        assert_eq!(read(u.home.join("murmuria-core")), "old");
        u.mark_ready().unwrap();
        assert_eq!(u.ready().as_deref(), Some("abc"));
        u.apply().unwrap();
        assert_eq!(read(u.home.join("murmuria-core")), "new");
        assert_eq!(read(u.home.join("ui").join("index.html")), "new");
        assert_eq!(read(u.home.join(COMMIT)), "abc\n");
        assert_eq!(read(u.home.join("other")), "old");
        assert!(!u.home.join("ready").exists() && !u.staged().exists());
        assert!(u.trying());
        u.proved();
        assert!(!u.trying());
        end(&u);
    }

    #[test]
    fn a_version_that_does_not_stay_up_gives_way_to_the_previous_one_and_its_database() {
        let u = setup("undo");
        u.mark_ready().unwrap();
        u.apply().unwrap();
        fs::write(u.data.join("murmuria.db"), "migrated").unwrap();
        fs::write(u.data.join("murmuria.db-wal"), "new").unwrap();
        u.undo().unwrap();
        u.fail("abc", Failure::Start);
        assert_eq!(read(u.home.join("murmuria-core")), "old");
        assert!(
            !u.home.join("ui").exists(),
            "the previous one had none here"
        );
        assert_eq!(read(u.data.join("murmuria.db")), "old");
        assert!(!u.data.join("murmuria.db-wal").exists());
        assert!(!u.trying());
        assert_eq!(u.failed(), Some(("abc".into(), Failure::Start)));
        end(&u);
    }

    #[test]
    fn a_second_swap_replaces_what_the_first_one_kept() {
        let u = setup("twice");
        u.mark_ready().unwrap();
        u.apply().unwrap();
        fs::create_dir_all(u.staged()).unwrap();
        fs::write(u.staged().join("murmuria-core"), "newer").unwrap();
        fs::write(u.staged().join(COMMIT), "def").unwrap();
        u.mark_ready().unwrap();
        u.apply().unwrap();
        assert_eq!(read(u.home.join("murmuria-core")), "newer");
        assert_eq!(read(u.home.join("ui").join("index.html")), "new");
        u.undo().unwrap();
        assert_eq!(read(u.home.join("murmuria-core")), "new");
        assert_eq!(read(u.home.join(COMMIT)), "abc\n");
        end(&u);
    }

    #[test]
    fn a_swap_cut_in_the_middle_is_undone() {
        let u = setup("cut");
        u.mark_ready().unwrap();
        u.apply().unwrap();
        // As if the computer went off with the core moved away and the new one not there yet.
        fs::remove_file(u.home.join("murmuria-core")).unwrap();
        assert!(u.trying());
        u.undo().unwrap();
        assert_eq!(read(u.home.join("murmuria-core")), "old");
        end(&u);
    }
}
