// Deletes on GitHub the remote branches already merged into main.
//
// Run from any clone of the repository (single file, std only):
//   rustc -O scripts/prune-merged-branches.rs -o prune-merged-branches
//   ./prune-merged-branches                  # dry run: only lists
//   ./prune-merged-branches --delete         # really deletes
//
// Options:
//   --delete         delete for real (without it nothing is touched)
//   --remote <name>  remote to clean (default: origin)
//   --base <branch>  branch the others must be merged into (default: main)
//   --prefix <text>  only consider branches starting with it (e.g. task/)
//   --no-fetch       do not run `git fetch --prune` first
//
// `main` and `release` are protected and never listed or deleted.
// Uses only git and the credentials you already have configured.
// Note: branches merged by squash/rebase are not detected as merged.

use std::process::{exit, Command};

const PROTECTED: [&str; 3] = ["main", "release", "HEAD"];

fn git(args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Picks, from full ref names (`refs/remotes/<remote>/<branch>`), the branches of
/// `remote` that may be deleted: never a protected one nor `base`.
fn select(listing: &str, remote: &str, base: &str, prefix: &str) -> Vec<String> {
    let head = format!("refs/remotes/{remote}/");
    listing
        .lines()
        .map(str::trim)
        .filter_map(|l| l.strip_prefix(head.as_str()))
        .filter(|b| !b.is_empty() && !PROTECTED.contains(b) && *b != base)
        .filter(|b| b.starts_with(prefix))
        .map(String::from)
        .collect()
}

fn run() -> Result<(), String> {
    let mut delete = false;
    let mut fetch = true;
    let mut remote = "origin".to_string();
    let mut base = "main".to_string();
    let mut prefix = String::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--delete" => delete = true,
            "--no-fetch" => fetch = false,
            "--remote" => remote = args.next().ok_or("--remote needs a value")?,
            "--base" => base = args.next().ok_or("--base needs a value")?,
            "--prefix" => prefix = args.next().ok_or("--prefix needs a value")?,
            other => return Err(format!("unknown option: {other}")),
        }
    }
    if fetch {
        git(&["fetch", "--prune", &remote])?;
    }
    let base_ref = format!("refs/remotes/{remote}/{base}");
    let listing = git(&["branch", "-r", "--merged", &base_ref, "--format=%(refname)"])?;
    let branches = select(&listing, &remote, &base, &prefix);

    if branches.is_empty() {
        println!("No merged branches to delete in {remote}.");
        return Ok(());
    }
    let mode = if delete { "DELETING" } else { "DRY RUN (would delete)" };
    println!("{mode} {} branch(es) of {remote} merged into {base}:", branches.len());
    let mut failed = 0;
    for b in &branches {
        if !delete {
            println!("  {b}");
            continue;
        }
        match git(&["push", &remote, "--delete", b]) {
            Ok(_) => println!("  deleted {b}"),
            Err(e) => {
                failed += 1;
                eprintln!("  FAILED {b}: {e}");
            }
        }
    }
    if !delete {
        println!("Nothing was deleted. Add --delete to delete them.");
    }
    if failed > 0 {
        return Err(format!("{failed} deletion(s) failed"));
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        exit(1);
    }
}

// Tests: rustc --test scripts/prune-merged-branches.rs -o <folder>/prune-tests && <folder>/prune-tests
#[cfg(test)]
mod tests {
    use super::select;

    const LISTING: &str = "refs/remotes/origin/HEAD
refs/remotes/origin/main
refs/remotes/origin/release
refs/remotes/origin/task/1-a
refs/remotes/origin/task/2-b
refs/remotes/origin/feature/x
refs/remotes/fork/task/9-z
refs/remotes/origin-old/task/8-y
";

    #[test]
    fn skips_protected_and_other_remotes() {
        let got = select(LISTING, "origin", "main", "");
        assert_eq!(got, ["task/1-a", "task/2-b", "feature/x"]);
    }

    #[test]
    fn prefix_filters() {
        assert_eq!(select(LISTING, "origin", "main", "task/"), ["task/1-a", "task/2-b"]);
    }

    #[test]
    fn main_and_release_stay_protected_with_another_base() {
        let got = select(LISTING, "origin", "feature/x", "");
        assert_eq!(got, ["task/1-a", "task/2-b"]);
    }

    #[test]
    fn other_remote() {
        assert_eq!(select(LISTING, "fork", "main", ""), ["task/9-z"]);
    }
}
