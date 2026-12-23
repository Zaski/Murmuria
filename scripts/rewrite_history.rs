//! Removes the old generic root `CLAUDE.md` from the history of `main` and `release`.
//!
//! Single file, standard library only (it calls `git`). Build and run:
//!
//!     rustc --edition 2024 -O scripts/rewrite_history.rs -o rewrite_history
//!     ./rewrite_history --repo <your working copy>              # simulation (default)
//!     ./rewrite_history --repo <your working copy> --execute    # backup + rewrite in a clone
//!
//! The script NEVER touches the working copy it is pointed at (it only reads it), never
//! pushes and never changes any remote. The rewrite always happens in a separate, clean
//! clone. With `--execute` that clone, a mirror backup and an old->new hash map are
//! left next to the repository (or in `--out DIR`) for the manual steps of the guide.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "CLAUDE.md";
const BRANCHES: [&str; 2] = ["main", "release"];

type Res<T> = Result<T, String>;

// ---------------------------------------------------------------- git helpers

fn run(dir: &Path, args: &[&str], input: Option<String>, envs: &[(&str, &str)]) -> Res<std::process::Output> {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir).args(["-c", "core.quotepath=false"]).args(args);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: git and the shells filter-branch starts never open a console.
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("cannot run git: {e}"))?;
    let writer = input.map(|text| {
        let mut stdin = child.stdin.take().expect("piped stdin");
        std::thread::spawn(move || {
            let _ = stdin.write_all(text.as_bytes());
        })
    });
    let out = child.wait_with_output().map_err(|e| format!("git failed: {e}"))?;
    if let Some(w) = writer {
        let _ = w.join();
    }
    Ok(out)
}

fn git(dir: &Path, args: &[&str]) -> Res<String> {
    git_env(dir, args, &[])
}

fn git_env(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> Res<String> {
    let out = run(dir, args, None, envs)?;
    if !out.status.success() {
        return Err(format!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

fn git_ok(dir: &Path, args: &[&str]) -> bool {
    run(dir, args, None, &[]).map(|o| o.status.success()).unwrap_or(false)
}

fn git_stdin(dir: &Path, args: &[&str], input: String) -> Res<String> {
    let out = run(dir, args, Some(input), &[])?;
    if !out.status.success() {
        return Err(format!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

/// For each commit, whether its tree contains the root `CLAUDE.md`.
fn presence(repo: &Path, commits: &[String]) -> Res<Vec<bool>> {
    if commits.is_empty() {
        return Ok(vec![]);
    }
    let input: String = commits.iter().map(|c| format!("{c}:{FILE}\n")).collect();
    let out = git_stdin(repo, &["cat-file", "--batch-check"], input)?;
    let flags: Vec<bool> = out.lines().map(|l| !l.ends_with("missing")).collect();
    if flags.len() != commits.len() {
        return Err("unexpected answer from git cat-file".into());
    }
    Ok(flags)
}

fn short(h: &str) -> &str {
    &h[..h.len().min(8)]
}

fn subjects(repo: &Path, commits: &[String]) -> Res<HashMap<String, String>> {
    let mut map = HashMap::new();
    if commits.is_empty() {
        return Ok(map);
    }
    let out = git_stdin(
        repo,
        &["log", "--no-walk=unsorted", "--stdin", "--format=%H%x09%s"],
        commits.join("\n") + "\n",
    )?;
    for line in out.lines() {
        if let Some((h, s)) = line.split_once('\t') {
            map.insert(h.to_string(), s.to_string());
        }
    }
    Ok(map)
}

fn remove_dir_force(path: &Path) {
    fn unlock(p: &Path) {
        if let Ok(meta) = fs::symlink_metadata(p) {
            let mut perms = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = fs::set_permissions(p, perms);
            if meta.is_dir() {
                if let Ok(rd) = fs::read_dir(p) {
                    for e in rd.flatten() {
                        unlock(&e.path());
                    }
                }
            }
        }
    }
    unlock(path);
    let _ = fs::remove_dir_all(path);
}

// ------------------------------------------------------------------ reporting

struct Report {
    blocking: Vec<String>,
}

impl Report {
    fn ok(&mut self, cond: bool, good: &str, bad: &str) {
        if cond {
            println!("  [ok]   {good}");
        } else {
            println!("  [FAIL] {bad}");
            self.blocking.push(bad.to_string());
        }
    }
    fn warn(&mut self, msg: &str) {
        println!("  [warn] {msg}");
    }
}

struct Branch {
    name: &'static str,
    src_ref: String,
    sha: String,
}

struct Opts {
    repo: PathBuf,
    execute: bool,
    out: Option<PathBuf>,
}

fn parse_args() -> Res<Opts> {
    let mut o = Opts { repo: PathBuf::from("."), execute: false, out: None };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--repo" => o.repo = PathBuf::from(args.next().ok_or("--repo needs a path")?),
            "--out" => o.out = Some(PathBuf::from(args.next().ok_or("--out needs a folder")?)),
            "--execute" => o.execute = true,
            "-h" | "--help" => {
                println!(
                    "Usage: rewrite_history [--repo PATH] [--execute] [--out DIR]\n\n\
                     Default: simulation. Reads PATH, rewrites a throwaway clone, verifies, prints the report and\n\
                     deletes the clone. --execute also makes a mirror backup and keeps the rewritten clone and\n\
                     the hash map in DIR (default: next to PATH). Nothing is ever pushed."
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(o)
}

// ----------------------------------------------------------------------- main

fn main() {
    match real_main() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    }
}

fn real_main() -> Res<i32> {
    let opts = parse_args()?;
    let top = git(&opts.repo, &["rev-parse", "--show-toplevel"])?;
    let repo = PathBuf::from(&top);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let name = repo.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "repo".into());
    println!(
        "== Remove {FILE} from the history of main and release ({}) ==\n",
        if opts.execute { "EXECUTE: backup + rewrite in a clean clone" } else { "SIMULATION" }
    );
    let mut rep = Report { blocking: vec![] };

    // 1. Preconditions -------------------------------------------------------
    println!("1. Preconditions");
    // Untracked files (the local CLAUDE.md, new scripts) are never read by the rewrite, so only
    // tracked changes block it.
    let status = git(&repo, &["status", "--porcelain", "--untracked-files=no"])?;
    let dirty = status.lines().count();
    rep.ok(dirty == 0, "no unsaved changes to tracked files", &format!("unsaved changes to tracked files ({dirty} entries); commit or stash them"));
    let wt = git(&repo, &["worktree", "list", "--porcelain"])?;
    let extra = wt.lines().filter(|l| l.starts_with("worktree ")).count().saturating_sub(1);
    rep.ok(extra == 0, "no task worktrees (no task in progress)", &format!("{extra} other worktree(s): tasks in progress; finish or remove them first"));
    let mut midway = false;
    for marker in ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply"] {
        if let Ok(p) = git(&repo, &["rev-parse", "--git-path", marker]) {
            if repo.join(&p).exists() || Path::new(&p).exists() {
                midway = true;
            }
        }
    }
    rep.ok(!midway, "no merge/rebase/cherry-pick in progress", "a merge, rebase or cherry-pick is in progress");
    let local_claude = repo.join(FILE).exists();
    let tracked = git_ok(&repo, &["ls-files", "--error-unmatch", "--", FILE]);
    if local_claude && !tracked {
        println!("  [ok]   local {FILE} exists and is not tracked: the rewrite will not touch it");
    } else if tracked {
        rep.ok(false, "", &format!("{FILE} is tracked in the current checkout; remove it from the index first"));
    } else {
        rep.warn(&format!("there is no local {FILE} in the working copy (nothing to preserve)"));
    }

    // Which refs are rewritten.
    let mut branches: Vec<Branch> = vec![];
    for b in BRANCHES {
        let local = format!("refs/heads/{b}");
        let remote = format!("refs/remotes/origin/{b}");
        let l = git(&repo, &["rev-parse", "--verify", "-q", &local]).ok();
        let r = git(&repo, &["rev-parse", "--verify", "-q", &remote]).ok();
        match (l, r) {
            (Some(l), Some(r)) if l != r => {
                rep.ok(false, "", &format!("local {b} and origin/{b} differ; fetch/pull until they match"));
                branches.push(Branch { name: b, src_ref: local, sha: l });
            }
            (Some(l), _) => branches.push(Branch { name: b, src_ref: local, sha: l }),
            (None, Some(r)) => branches.push(Branch { name: b, src_ref: remote, sha: r }),
            (None, None) => rep.warn(&format!("branch {b} not found (skipped)")),
        }
    }
    rep.ok(branches.iter().any(|b| b.name == "main"), "main found", "branch main not found");
    if !rep.blocking.iter().any(|m| m.contains("not found")) {
        for b in &branches {
            println!("  [ok]   {} = {} ({})", b.name, short(&b.sha), b.src_ref);
        }
    }
    let pending = git(&repo, &["for-each-ref", "--format=%(refname:short)", "refs/heads/task/"]).unwrap_or_default();
    if !pending.is_empty() {
        rep.warn(&format!(
            "task/* branches (rebuild the unmerged ones on the new history): {}",
            pending.lines().collect::<Vec<_>>().join(", ")
        ));
    }
    if branches.is_empty() {
        return Err("nothing to rewrite".into());
    }

    // 2. Where the file appears ---------------------------------------------
    println!("\n2. Commits that contain {FILE}");
    let shas: Vec<&str> = branches.iter().map(|b| b.sha.as_str()).collect();
    let mut a = vec!["rev-list", "--parents", "--topo-order", "--reverse"];
    a.extend(shas.iter());
    let listing = git(&repo, &a)?;
    let commits: Vec<(String, Vec<String>)> = listing
        .lines()
        .map(|l| {
            let mut it = l.split_whitespace().map(String::from);
            (it.next().unwrap_or_default(), it.collect())
        })
        .collect();
    let ids: Vec<String> = commits.iter().map(|(c, _)| c.clone()).collect();
    let present = presence(&repo, &ids)?;
    let present_set: HashSet<&String> = ids.iter().zip(&present).filter(|(_, p)| **p).map(|(c, _)| c).collect();
    let all_subjects = subjects(&repo, &ids)?;
    for b in &branches {
        let anc: HashSet<String> = git(&repo, &["rev-list", &b.sha])?.lines().map(String::from).collect();
        let mine: Vec<&String> = ids.iter().filter(|c| anc.contains(*c) && present_set.contains(c)).collect();
        println!("  {}: {} of {} commits contain it", b.name, mine.len(), anc.len());
        for c in &mine {
            println!("      {}  {}", short(c), all_subjects.get(*c).map(String::as_str).unwrap_or(""));
        }
    }
    let other_paths = git(&repo, &["log", "--name-only", "--format=", &branches[0].sha])
        .unwrap_or_default()
        .lines()
        .filter(|p| p.ends_with("CLAUDE.md") && *p != FILE)
        .map(String::from)
        .collect::<HashSet<_>>();
    if !other_paths.is_empty() {
        rep.warn(&format!("other CLAUDE.md files in history stay untouched: {other_paths:?}"));
    }

    // Predicted set of commits whose hash changes: those with the file and all their descendants.
    let mut predicted: HashSet<String> = HashSet::new();
    for ((c, parents), p) in commits.iter().zip(&present) {
        if *p || parents.iter().any(|x| predicted.contains(x)) {
            predicted.insert(c.clone());
        }
    }
    println!("  {} of {} commits would get a new hash", predicted.len(), commits.len());
    let mut tags_hit = vec![];
    for line in git(&repo, &["for-each-ref", "--format=%(refname:short) %(objectname) %(*objectname)", "refs/tags"])?.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        let target = f.get(2).filter(|s| !s.is_empty()).or(f.get(1));
        if target.is_some_and(|t| predicted.contains(*t)) {
            tags_hit.push(f[0].to_string());
        }
    }
    if !tags_hit.is_empty() {
        rep.warn(&format!("tags pointing into rewritten history (recreate by hand): {}", tags_hit.join(", ")));
    }
    // Other local or remote-tracking refs built on the old history keep the file reachable.
    let mut skip: HashSet<String> = HashSet::from(["refs/remotes/origin/HEAD".to_string()]);
    for b in BRANCHES {
        skip.insert(format!("refs/heads/{b}"));
        skip.insert(format!("refs/remotes/origin/{b}"));
    }
    let roots: Vec<&String> = commits.iter().filter(|(c, ps)| predicted.contains(c) && !ps.iter().any(|p| predicted.contains(p))).map(|(c, _)| c).collect();
    let mut others: Vec<String> = vec![];
    for r in &roots {
        let found = git(&repo, &["for-each-ref", "--format=%(refname)", "--contains", r, "refs/heads", "refs/remotes"])?;
        for name in found.lines() {
            if !skip.contains(name) && !name.starts_with("refs/heads/task/") && !others.iter().any(|o| o == name) {
                others.push(name.to_string());
            }
        }
    }
    // Refs that add the file in commits of their own, outside main and release.
    let mut lg = vec!["log", "--all", "--format=%H", "--not"];
    lg.extend(shas.iter());
    lg.extend(["--", FILE]);
    let own: Vec<String> = git(&repo, &lg)?.lines().map(String::from).collect();
    for c in &own {
        let found = git(&repo, &["for-each-ref", "--format=%(refname)", "--contains", c, "refs/heads", "refs/remotes"])?;
        for name in found.lines() {
            if !name.starts_with("refs/heads/task/") && !others.iter().any(|o| o == name) {
                others.push(name.to_string());
            }
        }
    }
    if !others.is_empty() {
        rep.warn(&format!(
            "other refs still reach the old history (delete or rebuild them; on GitHub check `git ls-remote origin`): {}",
            others.join(", ")
        ));
    }

    // 3. Backup ----------------------------------------------------------------
    println!("\n3. Backup");
    let base = opts.out.clone().unwrap_or_else(|| repo.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(".")));
    let backup = base.join(format!("{name}-backup-{stamp}.git"));
    let kept = base.join(format!("{name}-rewritten-{stamp}"));
    let map_file = base.join(format!("{name}-hash-map-{stamp}.txt"));
    if !opts.execute {
        println!("  (simulation) would create the mirror backup {}", backup.display());
    } else if rep.blocking.is_empty() {
        fs::create_dir_all(&base).map_err(|e| e.to_string())?;
        git(&base, &["clone", "--quiet", "--mirror", "--no-hardlinks", &top, &backup.to_string_lossy()])?;
        let before = git(&repo, &["for-each-ref", "--format=%(refname) %(objectname)"])?;
        let after = git(&backup, &["for-each-ref", "--format=%(refname) %(objectname)"])?;
        let mut b: Vec<&str> = before.lines().collect();
        let mut a2: Vec<&str> = after.lines().collect();
        b.sort();
        a2.sort();
        rep.ok(
            b == a2 && git_ok(&backup, &["fsck", "--connectivity-only", "--no-dangling"]),
            &format!("mirror backup created and verified: {}", backup.display()),
            "the backup does not match the repository",
        );
    }
    if opts.execute && !rep.blocking.is_empty() {
        println!("\nAborted before rewriting: {} blocking problem(s). Nothing was changed.", rep.blocking.len());
        return Ok(2);
    }

    // 4. Rewrite in a clean, separate clone -------------------------------------
    println!("\n4. Rewrite in a separate clean clone");
    let work = if opts.execute { kept.clone() } else { std::env::temp_dir().join(format!("{name}-sim-{}-{stamp}", std::process::id())) };
    let parent = work.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
    let result = rewrite_and_verify(&repo, &work, &branches, &commits, &present, &predicted, &all_subjects, &map_file, opts.execute, &mut rep);
    if !opts.execute {
        remove_dir_force(&work);
        println!("\n(simulation) the temporary clone was deleted; nothing was written or changed.");
    }
    result?;

    println!();
    if !rep.blocking.is_empty() {
        println!("RESULT: {} problem(s):", rep.blocking.len());
        for m in &rep.blocking {
            println!("  - {m}");
        }
        return Ok(1);
    }
    if opts.execute {
        println!("RESULT: done. Nothing was pushed. Next, follow the manual steps of the guide.");
        println!("  rewritten clone : {}", work.display());
        println!("  mirror backup   : {}", backup.display());
        println!("  old->new hashes : {}", map_file.display());
    } else {
        println!("RESULT: simulation OK. Re-run with --execute (after the preconditions pass) to create the backup and the rewritten clone.");
    }
    Ok(0)
}

#[allow(clippy::too_many_arguments)]
fn rewrite_and_verify(
    repo: &Path,
    work: &Path,
    branches: &[Branch],
    commits: &[(String, Vec<String>)],
    present: &[bool],
    predicted: &HashSet<String>,
    subjects_of: &HashMap<String, String>,
    map_file: &Path,
    keep: bool,
    rep: &mut Report,
) -> Res<()> {
    let parent = work.parent().unwrap_or(Path::new("."));
    // The clone must use the same object format (sha1 or sha256) as the source to fetch from it.
    let format = git(repo, &["rev-parse", "--show-object-format"])?;
    let format_arg = format!("--object-format={format}");
    git(parent, &["init", "--quiet", &format_arg, &work.to_string_lossy()])?;
    git(work, &["config", "core.autocrlf", "false"])?;
    git(work, &["symbolic-ref", "HEAD", "refs/heads/rewrite-scratch"])?;
    let repo_s = repo.to_string_lossy().to_string();
    for b in branches {
        let spec = format!("+{}:refs/heads/{}", b.src_ref, b.name);
        git(work, &["fetch", "--quiet", "--no-tags", &repo_s, &spec])?;
        if git(work, &["rev-parse", &format!("refs/heads/{}", b.name)])? != b.sha {
            return Err(format!("the clone of {} does not match the source", b.name));
        }
    }
    git(work, &["checkout", "--quiet", branches[0].name])?;
    println!("  clean clone ready; running git filter-branch (only {FILE} is removed)");

    let map_tmp = work.join(".git").join("murmuria-hash-map");
    let map_arg = map_tmp.to_string_lossy().replace('\\', "/");
    let commit_filter = "new=$(git_commit_non_empty_tree \"$@\"); printf '%s %s\\n' \"$GIT_COMMIT\" \"$new\" >> \"$MURMURIA_MAP\"; echo \"$new\"";
    let index_filter = format!("git rm --cached --ignore-unmatch -q -- {FILE}");
    let refs: Vec<String> = branches.iter().map(|b| format!("refs/heads/{}", b.name)).collect();
    let mut args = vec!["filter-branch", "-f", "--index-filter", index_filter.as_str(), "--commit-filter", commit_filter, "--"];
    args.extend(refs.iter().map(String::as_str));
    git_env(work, &args, &[("FILTER_BRANCH_SQUELCH_WARNING", "1"), ("MURMURIA_MAP", &map_arg)])?;

    let text = fs::read_to_string(&map_tmp).map_err(|e| format!("no hash map produced: {e}"))?;
    let map: HashMap<String, String> = text
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();

    // What really changed.
    println!("\n5. Commits that change (old -> new)");
    let changed: Vec<&(String, Vec<String>)> = commits.iter().filter(|(c, _)| map.get(c).is_some_and(|n| n != c)).collect();
    let mut dropped = 0;
    for (c, parents) in &changed {
        let new = &map[c];
        let gone = parents.first().and_then(|p| map.get(p)).is_some_and(|np| np == new);
        if gone {
            dropped += 1;
        }
        println!(
            "  {} -> {}  {}{}",
            short(c),
            short(new),
            subjects_of.get(c).map(String::as_str).unwrap_or(""),
            if gone { "   [becomes empty: dropped]" } else { "" }
        );
    }
    let actual: HashSet<&String> = changed.iter().map(|(c, _)| c).collect();
    let same = actual.len() == predicted.len() && predicted.iter().all(|c| actual.contains(c));
    if !same {
        rep.warn("the commits that change differ from the prediction (signed commits or odd metadata?); the list above is the real one");
    }
    println!("  {} commit(s) change, {} of them dropped because they only removed {FILE}", changed.len(), dropped);

    // Verification.
    println!("\n6. Verification");
    let present_of: HashMap<&String, bool> = commits.iter().map(|(c, _)| c).zip(present.iter().copied()).collect();
    let mut bad = 0;
    for (c, _) in &changed {
        let new = &map[c];
        let diff = git(work, &["diff-tree", "-r", "--name-status", "--no-renames", c, new])?;
        let expected = if present_of[c] { format!("D\t{FILE}") } else { String::new() };
        if diff.trim() != expected {
            bad += 1;
            println!("      tree of {} differs from its original beyond {FILE}: {:?}", short(c), diff);
        }
    }
    rep.ok(
        bad == 0,
        &format!(
            "every rewritten commit has exactly the original tree{}",
            if changed.iter().any(|(c, _)| present_of[c]) { format!(": the only change is the absence of {FILE}") } else { String::new() }
        ),
        &format!("{bad} rewritten commit(s) differ from the original beyond {FILE}"),
    );
    for b in branches {
        let new = map.get(&b.sha).cloned().unwrap_or_default();
        let new_ref = git(work, &["rev-parse", &format!("refs/heads/{}", b.name)])?;
        let t_old = git(work, &["rev-parse", &format!("{}^{{tree}}", b.sha)])?;
        let t_new = git(work, &["rev-parse", &format!("{new_ref}^{{tree}}")])?;
        rep.ok(new == new_ref, &format!("{}: {} -> {}", b.name, short(&b.sha), short(&new_ref)), &format!("{}: tip does not match the hash map", b.name));
        let diff_tip = git(work, &["diff-tree", "-r", "--name-status", "--no-renames", &b.sha, &new_ref])?;
        let tip_had = present_of.get(&b.sha).copied().unwrap_or(false);
        rep.ok(
            diff_tip.trim() == if tip_had { format!("D\t{FILE}") } else { String::new() },
            &format!("{}: final tree {} the original one{}", b.name, if t_old == t_new { "is identical to" } else { "equals" }, if tip_had { format!(" without {FILE}") } else { String::new() }),
            &format!("{}: final tree differs from the original", b.name),
        );
    }
    let new_ids: Vec<String> = git(work, &{
        let mut v = vec!["rev-list", "--topo-order"];
        v.extend(refs.iter().map(String::as_str));
        v
    })?
    .lines()
    .map(String::from)
    .collect();
    let still = presence(work, &new_ids)?.iter().filter(|p| **p).count();
    rep.ok(still == 0, &format!("no commit of the new history contains {FILE} ({} commits)", new_ids.len()), &format!("{still} commit(s) of the new history still contain {FILE}"));

    // The untracked local CLAUDE.md must survive checkouts of the new history.
    let sentinel = "local-file-that-must-survive\n";
    let path = work.join(FILE);
    fs::write(&path, sentinel).map_err(|e| e.to_string())?;
    let mut survives = true;
    for b in branches {
        survives &= git_ok(work, &["checkout", "--quiet", b.name]);
        survives &= git_ok(work, &["reset", "--quiet", "--hard"]);
        survives &= fs::read_to_string(&path).map(|s| s == sentinel).unwrap_or(false);
        survives &= git(work, &["status", "--porcelain"])? == format!("?? {FILE}");
        survives &= !git_ok(work, &["ls-files", "--error-unmatch", "--", FILE]);
    }
    rep.ok(survives, &format!("an untracked local {FILE} survives checkout and reset --hard on the new branches"), &format!("the untracked local {FILE} was altered by checking out the new history"));
    let _ = fs::remove_file(&path);
    git(work, &["checkout", "--quiet", branches[0].name])?;

    if keep && rep.blocking.is_empty() {
        // One `old new` line for every commit of main and release, changed or not, so any old
        // hash (a task branch's merge base, a hash cited in the docs) can be looked up.
        let mut lines: Vec<String> = commits
            .iter()
            .map(|(c, _)| format!("{c} {}", map.get(c).map(String::as_str).unwrap_or(c)))
            .collect();
        lines.push(String::new());
        fs::write(map_file, lines.join("\n")).map_err(|e| e.to_string())?;
        // Leave a clean clone: no remote, no original refs, no old objects.
        for r in git(work, &["for-each-ref", "--format=%(refname)", "refs/original", "refs/remotes"])?.lines() {
            git(work, &["update-ref", "-d", r])?;
        }
        git(work, &["reflog", "expire", "--expire=now", "--all"])?;
        git(work, &["gc", "--quiet", "--prune=now"])?;
        let _ = fs::remove_file(&map_tmp);
        println!("  clean clone finished: no remote, no old objects");
    }
    Ok(())
}
