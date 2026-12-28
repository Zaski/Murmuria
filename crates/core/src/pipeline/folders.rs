//! The folders of the worktrees, whatever Git leaves of them. On Windows `git worktree remove` can say it worked and
//! leave behind the links of the installed packages; the task could then never have a worktree there again.

use std::io;
use std::path::{Path, PathBuf};

use super::{git, set_writable};

/// Whether anything but folders and links is in there. What cannot be read counts as a file: it is never lost.
fn has_files(path: &Path) -> bool {
    let Ok(md) = std::fs::symlink_metadata(path) else {
        return true;
    };
    if md.file_type().is_symlink() {
        return false;
    }
    if !md.is_dir() {
        return true;
    }
    match std::fs::read_dir(path) {
        Ok(rd) => rd
            .into_iter()
            .any(|e| e.map_or(true, |e| has_files(&e.path()))),
        Err(_) => true,
    }
}

/// Remove a folder with everything in it; links go, what they point to stays.
fn remove(path: &Path) -> io::Result<()> {
    set_writable(path);
    std::fs::remove_dir_all(path)
}

/// Take a worktree away: by Git when `repo` knows it, and then whatever is still there.
pub(crate) async fn take_down(repo: Option<&Path>, path: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(path).is_err() {
        return Ok(());
    }
    if let Some(repo) = repo {
        let at = path.to_string_lossy().to_string();
        let _ = git(repo, &["worktree", "remove", "--force", &at]).await;
    }
    if std::fs::symlink_metadata(path).is_err() {
        return Ok(());
    }
    remove(path)
}

/// Make room for a new worktree at `path`, where a folder that is none may be in the way. With no file in it, it goes;
/// with any, it is moved aside and comes back, so nobody's work is lost.
pub(crate) fn make_room(path: &Path) -> Result<Option<PathBuf>, String> {
    if std::fs::symlink_metadata(path).is_err() {
        return Ok(None);
    }
    if !has_files(path) && remove(path).is_ok() {
        return Ok(None);
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let aside = (1..)
        .map(|n| path.with_file_name(format!("{name}-left-{n}")))
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .unwrap_or_default();
    std::fs::rename(path, &aside)
        .map_err(|e| format!("the old folder {} is in the way: {e}", path.display()))?;
    Ok(Some(aside))
}

/// Remove the empty remains of old worktrees under `root` (`p<project>/t<task>`). Called before any task runs. Returns
/// how many went.
pub(crate) fn sweep(root: &Path) -> usize {
    let folders = |dir: &Path, first: char| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| e.file_name().to_string_lossy().starts_with(first))
            .map(|e| e.path())
            .collect()
    };
    folders(root, 'p')
        .iter()
        .flat_map(|p| folders(p, 't'))
        .filter(|t| !has_files(t) && remove(t).is_ok())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("murmuria-folders-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A link to a folder, as the package manager leaves them.
    fn link(to: &Path, at: &Path) {
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(at)
                .arg(to)
                .output()
                .unwrap()
                .status
                .success()
        );
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    #[test]
    fn remains_of_links_alone_are_cleared_and_what_they_point_to_stays() {
        let dir = root("links");
        let real = dir.join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("kept.txt"), "kept").unwrap();
        let old = dir.join("p1").join("t1");
        std::fs::create_dir_all(old.join("node_modules")).unwrap();
        link(&real, &old.join("node_modules").join("one"));
        link(&dir.join("p1"), &old.join("node_modules").join("up"));
        assert_eq!(make_room(&old), Ok(None));
        assert!(!old.exists());
        assert!(real.join("kept.txt").is_file());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_folder_with_a_file_is_moved_aside_never_deleted() {
        let dir = root("aside");
        let old = dir.join("t1");
        for n in 1..=2 {
            std::fs::create_dir_all(old.join("src")).unwrap();
            std::fs::write(old.join("src").join("work.txt"), "work").unwrap();
            let aside = dir.join(format!("t1-left-{n}"));
            assert_eq!(make_room(&old), Ok(Some(aside.clone())));
            assert!(!old.exists());
            assert!(aside.join("src").join("work.txt").is_file());
        }
        assert_eq!(make_room(&old), Ok(None));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_sweep_takes_only_empty_remains() {
        let dir = root("sweep");
        let p = dir.join("p1");
        std::fs::create_dir_all(p.join("t1").join("ui").join("node_modules")).unwrap();
        std::fs::create_dir_all(p.join("t2")).unwrap();
        std::fs::write(p.join("t2").join(".git"), "gitdir: elsewhere").unwrap();
        std::fs::create_dir_all(p.join("other")).unwrap();
        assert_eq!(sweep(&dir), 1);
        assert!(!p.join("t1").exists());
        assert!(p.join("t2").join(".git").is_file());
        assert!(p.join("other").exists());
        assert_eq!(sweep(&dir.join("missing")), 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
