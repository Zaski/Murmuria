//! Git for an order's change outside the normal commit: taken out of the piece's worktree as a patch while the owner
//! decides, put back, or discarded when the order is dropped; and the worktrees of a parallel order's parts.
//!
//! A part works in a detached worktree of its own, made from the piece's worktree's HEAD: no branch, no commit. Its
//! change comes back as a binary patch, which the core merges into the piece's worktree.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::pipeline::{clean_link, copy_links, git, git_exact, shared_changes, shared_repos};

/// Where seat `slot` of order `order` works: `<root>/p<project>/t<order>-m<slot>`.
pub(crate) fn member_dir(root: &Path, project: i64, order: i64, slot: i64) -> PathBuf {
    root.join(format!("p{project}"))
        .join(format!("t{order}-m{slot}"))
}

/// The seat and order of a folder [`member_dir`] names.
fn member_of_dir(name: &str) -> Option<(i64, i64)> {
    let (order, slot) = name.strip_prefix('t')?.split_once("-m")?;
    Some((order.parse().ok()?, slot.parse().ok()?))
}

/// A part's worktree, detached at `from` with the project's linked paths; one already there is reused, so a part
/// cut short finds its work again. True when it was reused.
pub(crate) async fn member_worktree(
    folder: &Path,
    root: &Path,
    project: i64,
    order: i64,
    slot: i64,
    from: &str,
    links: &[String],
) -> Result<(PathBuf, bool), String> {
    let dir = member_dir(root, project, order, slot);
    let reused = dir.join(".git").exists();
    if !reused {
        if std::fs::symlink_metadata(&dir).is_ok() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        let _ = std::fs::create_dir_all(dir.parent().unwrap_or(root));
        let _ = git(folder, &["worktree", "prune"]).await;
        let at = dir.to_string_lossy().to_string();
        git(folder, &["worktree", "add", "--detach", &at, from]).await?;
    }
    copy_links(folder, &dir, links).await;
    Ok((dir, reused))
}

/// Everything changed in a worktree since `from`, staged, as a binary patch; empty when nothing.
pub(crate) async fn member_patch(wt: &Path, from: &str) -> Result<String, String> {
    git(wt, &["add", "-A"]).await?;
    git_exact(wt, &["diff", "--cached", "--binary", from]).await
}

/// Remove a part's worktree; nothing of it stays, not even in Git's list. Never fails: what could not be removed
/// comes back as warnings.
pub(crate) async fn remove_member(
    folder: &Path,
    root: &Path,
    project: i64,
    order: i64,
    slot: i64,
) -> Vec<String> {
    let dir = member_dir(root, project, order, slot);
    let mut warnings = Vec::new();
    if std::fs::symlink_metadata(&dir).is_ok() {
        let at = dir.to_string_lossy().to_string();
        if git(folder, &["worktree", "remove", "--force", &at])
            .await
            .is_err()
            && let Err(e) = std::fs::remove_dir_all(&dir)
        {
            warnings.push(format!(
                "The folder of part {slot} could not be removed: {e}"
            ));
        }
    }
    let _ = git(folder, &["worktree", "prune"]).await;
    warnings
}

/// The worktree's state as a tree, everything staged: [`restore`] goes back to it.
pub(crate) async fn snapshot(wt: &Path) -> Result<String, String> {
    git(wt, &["add", "-A"]).await?;
    git(wt, &["write-tree"]).await
}

/// Back to a [`snapshot`]: the index and the files as they were, with what came since removed (ignored files and
/// the linked copies stay).
pub(crate) async fn restore(wt: &Path, tree: &str, links: &[String]) -> Result<(), String> {
    git(wt, &["read-tree", "--reset", "-u", tree]).await?;
    clean(wt, links).await
}

/// Remove what Git does not track, never the ignored files nor the linked copies.
async fn clean(wt: &Path, links: &[String]) -> Result<(), String> {
    let keep: Vec<String> = links
        .iter()
        .filter_map(|r| clean_link(r))
        .map(|r| format!("--exclude=/{r}"))
        .collect();
    let mut clean = vec!["clean", "-fdq"];
    clean.extend(keep.iter().map(String::as_str));
    git(wt, &clean).await.map(|_| ())
}

/// Merge a patch into a worktree with a three-way apply, staged. On a conflict the files stay with their markers and
/// unmerged, for the integrator; the error says why it stopped. `scratch` is a file outside the worktree.
pub(crate) async fn merge_patch(wt: &Path, patch: &str, scratch: &Path) -> Result<(), String> {
    if let Some(parent) = scratch.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(scratch, patch).map_err(|e| e.to_string())?;
    let file = scratch.to_string_lossy().to_string();
    let applied = git(wt, &["apply", "--index", "--3way", &file]).await;
    let _ = std::fs::remove_file(scratch);
    applied.map(|_| ())
}

/// The folders of parts whose order is no longer open (done, cancelled or gone) under `root/p<project>`: what a
/// crash left. `open` says whether an order is still open.
pub(crate) fn stale_members(root: &Path, project: i64, open: &dyn Fn(i64) -> bool) -> Vec<i64> {
    let Ok(entries) = std::fs::read_dir(root.join(format!("p{project}"))) else {
        return Vec::new();
    };
    let mut orders: Vec<i64> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| member_of_dir(&e.file_name().to_string_lossy()))
        .map(|(order, _)| order)
        .filter(|order| !open(*order))
        .collect();
    orders.sort_unstable();
    orders.dedup();
    orders
}

/// Everything the order changed in the worktree, staged, as a binary patch against its HEAD; empty when nothing.
pub(crate) async fn change_patch(wt: &Path) -> Result<String, String> {
    git(wt, &["add", "-A"]).await?;
    git_exact(wt, &["diff", "--cached", "--binary", "HEAD"]).await
}

/// Keep the worktree's change, already staged, as a commit named `name` on top of its HEAD. The branch stays where it
/// is.
pub(crate) async fn keep_as_ref(wt: &Path, name: &str, message: &str) -> Result<(), String> {
    let tree = git(wt, &["write-tree"]).await?;
    let commit = git(
        wt,
        &["commit-tree", tree.trim(), "-p", "HEAD", "-m", message],
    )
    .await?;
    git(wt, &["update-ref", name, commit.trim()]).await?;
    Ok(())
}

pub(crate) async fn has_ref(wt: &Path, name: &str) -> bool {
    git(wt, &["rev-parse", "--verify", "--quiet", name])
        .await
        .is_ok()
}

/// What the order changed in each linked repository's copy: {"<rel>": "<patch>"}, only the changed ones.
pub(crate) async fn shared_patches(
    wt: &Path,
    folder: &Path,
    links: &[String],
) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for rel in shared_repos(folder, links) {
        let change = shared_changes(wt, rel).await?;
        if !change.is_empty() {
            out.insert(rel.to_owned(), change);
        }
    }
    Ok(out)
}

/// Back to the worktree's HEAD: tracked changes reset, new files removed. Ignored files and the linked copies stay,
/// and each linked repository's copy goes back to its own HEAD too.
pub(crate) async fn discard(wt: &Path, folder: &Path, links: &[String]) -> Result<(), String> {
    git(wt, &["reset", "-q", "--hard", "HEAD"]).await?;
    clean(wt, links).await?;
    for rel in shared_repos(folder, links) {
        let copy = wt.join(rel);
        if copy.join(".git").exists() {
            git(&copy, &["reset", "-q", "--hard", "HEAD"]).await?;
            git(&copy, &["clean", "-fdq"]).await?;
        }
    }
    Ok(())
}

/// Apply a patch to a worktree (or a linked repository's copy) and stage it. With `three_way`, what changed meanwhile
/// is merged; anything that does not apply leaves the worktree as it was and the error says why. `scratch` is a file
/// outside the worktree to write the patch to.
pub(crate) async fn apply(
    wt: &Path,
    patch: &str,
    scratch: &Path,
    three_way: bool,
) -> Result<(), String> {
    if let Some(parent) = scratch.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(scratch, patch).map_err(|e| e.to_string())?;
    let file = scratch.to_string_lossy().to_string();
    let mut args = vec!["apply", "--index"];
    if three_way {
        args.push("--3way");
    }
    args.push(&file);
    let applied = git(wt, &args).await;
    let _ = std::fs::remove_file(scratch);
    if let Err(e) = applied {
        // A three-way apply that stopped on conflicts leaves markers: nothing of it may stay.
        let _ = git(wt, &["reset", "-q", "--hard", "HEAD"]).await;
        return Err(e);
    }
    Ok(())
}
