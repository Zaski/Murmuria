//! Where the agents' builds go, and how much room they take. Every project has one folder of its own for them, outside
//! every working copy: in Murmuria's data folder, or in `murmuria-builds` inside the folder the owner chose in Settings
//! (another disk, say). Everything there can be built again, so when its disk runs short it is cleared before a task
//! starts, and what a folder no longer in use holds is cleared too.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use murmuria_supervisor::resources::GIB;

use crate::api::{AppState, Store};
use crate::steps;

/// The setting with the owner's folder: empty for Murmuria's data folder.
pub const KEY: &str = "builds.folder";

/// What must stay free on the disk the builds are on before a task starts.
pub const SPARE: u64 = 15 * GIB;

/// The folder Murmuria makes inside the owner's: what it clears is only ever in there.
const OWN: &str = "murmuria-builds";

type Free = dyn Fn(&Path) -> Option<u64> + Send + Sync;

/// The folders builds go to.
pub struct Builds {
    default: PathBuf,
    chosen: RwLock<Option<PathBuf>>,
    free: Box<Free>,
}

impl std::fmt::Debug for Builds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Builds").field(&self.root()).finish()
    }
}

/// Whether `v` can be the setting: empty, or the full path of a folder.
pub fn valid(v: &serde_json::Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.trim().is_empty() || Path::new(s.trim()).is_absolute())
}

impl Builds {
    /// Builds in `default` until another folder is chosen.
    pub fn new(default: PathBuf) -> Self {
        Self::with_free(default, murmuria_platform::free_space)
    }

    /// The same, with another way to read what is free on a folder's disk.
    pub fn with_free(
        default: PathBuf,
        free: impl Fn(&Path) -> Option<u64> + Send + Sync + 'static,
    ) -> Self {
        Self {
            default,
            chosen: RwLock::default(),
            free: Box::new(free),
        }
    }

    fn root(&self) -> PathBuf {
        let chosen = self.chosen.read().ok().and_then(|c| c.clone());
        chosen.unwrap_or_else(|| self.default.clone())
    }

    /// Build in `folder` from now on; empty goes back to the default. A folder that cannot be made (a disk that is
    /// not there now) leaves the default in use.
    pub fn choose(&self, folder: &str) {
        let folder = folder.trim();
        let want = (!folder.is_empty()).then(|| Path::new(folder).join(OWN));
        if self.chosen.read().is_ok_and(|c| *c == want) {
            return;
        }
        if let Some(dir) = &want
            && let Err(e) = std::fs::create_dir_all(dir)
        {
            steps::note(format!("builds stay where they are: {folder}: {e}"));
            return;
        }
        if let Ok(mut c) = self.chosen.write() {
            *c = want;
        }
    }

    /// The folder of a project's builds.
    pub fn of(&self, project: i64) -> PathBuf {
        self.root().join(format!("p{project}"))
    }

    /// Make room before a task of `project` starts, with nothing of it building: what is left in the default folder
    /// goes when the builds are elsewhere, and while the disk is short of [`SPARE`] first what only speeds up
    /// building the same code again goes, then the whole folder. Returns what was cleared.
    pub fn make_room(&self, project: i64) -> Vec<PathBuf> {
        let (dir, old) = (self.of(project), self.default.join(format!("p{project}")));
        let mut gone = Vec::new();
        let mut clear = |path: PathBuf| {
            if path.is_dir() {
                match std::fs::remove_dir_all(&path) {
                    Ok(()) => gone.push(path),
                    // A program that still has a file open: the next task tries again.
                    Err(e) => steps::note(format!("cannot clear {}: {e}", path.display())),
                }
            }
        };
        if old != dir {
            clear(old);
        }
        let short = || (self.free)(&dir).is_some_and(|free| free < SPARE);
        if short() {
            for profile in ["debug", "release"] {
                clear(dir.join(profile).join("incremental"));
            }
        }
        if short() {
            clear(dir.clone());
        }
        gone
    }
}

/// Follow the owner's setting.
pub async fn refresh<S: Store>(st: &AppState<S>) {
    let global = st.store.settings(None).await.unwrap_or_default();
    let folder = global.iter().find(|(k, v)| k == KEY && valid(v));
    let folder = folder.and_then(|(_, v)| v.as_str()).unwrap_or_default();
    st.pipeline.builds.choose(folder);
}

/// [`Builds::make_room`], away from the async threads: clearing a big folder takes a while.
pub async fn make_room(builds: Arc<Builds>, project: i64) {
    let step = steps::step(format!("room for the builds of project {project}"));
    let gone = tokio::task::spawn_blocking(move || builds.make_room(project)).await;
    for path in gone.unwrap_or_default() {
        step.say(format!("cleared {}", path.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("murmuria-builds-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fill(dir: &Path) {
        for d in ["debug/incremental/x", "debug/deps"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
            std::fs::write(dir.join(d).join("f"), "x").unwrap();
        }
    }

    /// Builds whose disk has, at each look, the next of `free`.
    fn builds(root: &Path, free: Vec<u64>) -> Builds {
        let free = Mutex::new(free);
        Builds::with_free(root.join("data"), move |_| {
            Some(free.lock().unwrap().remove(0))
        })
    }

    #[test]
    fn a_disk_with_room_keeps_everything() {
        let root = temp("room");
        let b = builds(&root, vec![SPARE, SPARE]);
        fill(&b.of(1));
        assert!(b.make_room(1).is_empty());
        assert!(b.of(1).join("debug/incremental/x/f").is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_short_disk_loses_the_incremental_part_first_and_then_the_rest() {
        let root = temp("short");
        let b = builds(&root, vec![SPARE - 1, SPARE, 0, 0]);
        fill(&b.of(1));
        fill(&b.of(2));
        assert_eq!(b.make_room(1), [b.of(1).join("debug").join("incremental")]);
        assert!(b.of(1).join("debug/deps/f").is_file());
        assert_eq!(b.make_room(1), [b.of(1)]);
        assert!(b.of(2).join("debug/deps/f").is_file(), "another project's");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_owners_folder_takes_the_builds_and_the_old_ones_go() {
        let root = temp("moved");
        let b = builds(&root, vec![SPARE; 4]);
        fill(&b.of(1));
        let (old, own) = (b.of(1), root.join("other"));
        std::fs::create_dir_all(own.join("p1")).unwrap();
        b.choose(&own.to_string_lossy());
        assert_eq!(b.of(1), own.join(OWN).join("p1"));
        assert_eq!(b.make_room(1), [old]);
        assert!(
            own.join("p1").is_dir(),
            "the owner's own folder is left alone"
        );
        b.choose("");
        assert_eq!(b.of(1), root.join("data").join("p1"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_not_used() {
        let root = temp("bad");
        std::fs::write(root.join("file"), "x").unwrap();
        let b = builds(&root, vec![]);
        b.choose(&root.join("file").to_string_lossy());
        assert_eq!(b.of(1), root.join("data").join("p1"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_setting_is_empty_or_a_full_path() {
        let full = std::env::temp_dir();
        assert!(valid(&json!("")) && valid(&json!(full.to_string_lossy())));
        assert!(!valid(&json!("target")) && !valid(&json!(3)));
    }
}
