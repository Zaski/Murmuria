//! The tree of processes Murmuria starts (record 0003): panic and the resource guard act on everything Murmuria, its
//! agents or its supervisor launched, registered or not, and never on the user's own programs. When the guardian
//! exits or crashes, all of them die with it, so there are never orphans.
//!
//! - Windows: the guardian puts itself in a Job Object with "kill on close". Every process it starts from then on,
//!   and their children, belong to the job; when the guardian's last handle closes, Windows kills the whole job.
//! - Linux: the guardian becomes a child subreaper, so orphaned descendants are re-parented to it and stay in its
//!   tree. Killing them when the guardian itself crashes is still to do (each child needs a parent-death signal).
//! - macOS: no kernel help; the tree is followed by parent process ids. Same pending gap as Linux.

use std::collections::{HashMap, HashSet};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// How this system keeps Murmuria's processes together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Containment {
    /// Windows Job Object with kill-on-close: nothing survives the guardian.
    JobObject,
    /// Linux child subreaper: orphans stay in the guardian's tree.
    Subreaper,
    /// Followed by parent process ids only.
    ParentIds,
}

#[cfg(windows)]
static JOB: std::sync::OnceLock<win32job::Job> = std::sync::OnceLock::new();

/// Put the current process, and every process it starts from now on, in one group that dies with it. Call it once,
/// first thing, in the guardian. Calling it again does nothing.
pub fn contain_tree() -> std::io::Result<Containment> {
    #[cfg(windows)]
    {
        if JOB.get().is_none() {
            let mut info = win32job::ExtendedLimitInfo::new();
            info.limit_kill_on_job_close();
            let job =
                win32job::Job::create_with_limit_info(&info).map_err(std::io::Error::other)?;
            job.assign_current_process()
                .map_err(std::io::Error::other)?;
            let _ = JOB.set(job);
        }
        Ok(Containment::JobObject)
    }
    #[cfg(target_os = "linux")]
    {
        nix::sys::prctl::set_child_subreaper(true).map_err(std::io::Error::other)?;
        Ok(Containment::Subreaper)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Ok(Containment::ParentIds)
    }
}

fn snapshot() -> System {
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    sys
}

/// Every process below `root`, children before their own children are visited (breadth first).
pub fn descendants(root: u32) -> Vec<u32> {
    let sys = snapshot();
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (pid, p) in sys.processes() {
        if let Some(parent) = p.parent() {
            children
                .entry(parent.as_u32())
                .or_default()
                .push(pid.as_u32());
        }
    }
    let (mut out, mut seen, mut queue) = (Vec::new(), HashSet::from([root]), vec![root]);
    while let Some(pid) = queue.pop() {
        for &c in children.get(&pid).into_iter().flatten() {
            if seen.insert(c) {
                out.push(c);
                queue.push(c);
            }
        }
    }
    out
}

/// Every process Murmuria started, as far as this system can tell, without the current one.
pub fn contained() -> Vec<u32> {
    let me = std::process::id();
    #[cfg(windows)]
    if let Some(job) = JOB.get()
        && let Ok(list) = job.query_process_id_list()
    {
        let mut pids: Vec<u32> = list
            .into_iter()
            .filter_map(|p| u32::try_from(p).ok())
            .filter(|p| *p != me)
            .collect();
        for d in descendants(me) {
            if !pids.contains(&d) {
                pids.push(d); // started before containment, or broke away: still Murmuria's
            }
        }
        return pids;
    }
    descendants(me)
}

/// Kill every process in `pids` except those in `keep` (the guardian's own window processes, the core server).
/// Returns how many were told to die.
pub fn kill_all(pids: &[u32], keep: &[u32]) -> usize {
    let sys = snapshot();
    let me = std::process::id();
    pids.iter()
        .rev() // deepest first, so parents do not respawn children
        .filter(|p| **p != me && !keep.contains(p))
        .filter_map(|p| sys.process(Pid::from_u32(*p)))
        .filter(|p| p.kill())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    fn long_child() -> Child {
        #[cfg(windows)]
        let mut c = Command::new("ping");
        #[cfg(windows)]
        c.args(["-n", "60", "127.0.0.1"]);
        #[cfg(not(windows))]
        let mut c = Command::new("sleep");
        #[cfg(not(windows))]
        c.arg("60");
        c.stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn")
    }

    fn gone(child: &mut Child) -> bool {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            if child.try_wait().ok().flatten().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    #[test]
    fn a_contained_child_is_listed_and_killed_but_kept_ones_survive() {
        contain_tree().expect("containment");
        assert_eq!(contain_tree().expect("twice is fine"), {
            #[cfg(windows)]
            {
                Containment::JobObject
            }
            #[cfg(target_os = "linux")]
            {
                Containment::Subreaper
            }
            #[cfg(not(any(windows, target_os = "linux")))]
            {
                Containment::ParentIds
            }
        });
        let mut victim = long_child();
        let mut kept = long_child();
        let pids = contained();
        assert!(
            pids.contains(&victim.id()) && pids.contains(&kept.id()),
            "{pids:?}"
        );
        assert!(kill_all(&[victim.id(), kept.id()], &[kept.id()]) >= 1);
        assert!(gone(&mut victim), "the victim died");
        assert!(kept.try_wait().unwrap().is_none(), "the kept one is alive");
        let _ = kept.kill();
        let _ = kept.wait();
    }

    #[test]
    fn descendants_follow_parent_ids() {
        let mut child = long_child();
        assert!(descendants(std::process::id()).contains(&child.id()));
        assert!(!descendants(child.id()).contains(&std::process::id()));
        let _ = child.kill();
        let _ = child.wait();
    }

    /// Run by `children_die_with_the_contained_process` in a separate process: contain, start a child, wait.
    #[test]
    fn contain_helper() {
        let Some(report) = std::env::var_os("MU_CONTAIN_HELPER") else {
            return;
        };
        contain_tree().expect("containment");
        let mut child = long_child();
        std::fs::write(report, child.id().to_string()).expect("report the child");
        std::thread::sleep(Duration::from_secs(60));
        let _ = child.kill();
        let _ = child.wait();
    }

    #[cfg(windows)]
    #[test]
    fn children_die_with_the_contained_process() {
        if std::env::var_os("MU_CONTAIN_HELPER").is_some() {
            return;
        }
        let report = std::env::temp_dir().join(format!("mu-contain-{}", std::process::id()));
        let _ = std::fs::remove_file(&report);
        let mut helper = Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "processes::tests::contain_helper",
                "--test-threads=1",
            ])
            .env("MU_CONTAIN_HELPER", &report)
            .stdout(Stdio::null())
            .spawn()
            .expect("helper");
        let t = Instant::now();
        let child: u32 = loop {
            if let Some(pid) = std::fs::read_to_string(&report)
                .ok()
                .and_then(|s| s.trim().parse().ok())
            {
                break pid;
            }
            assert!(
                t.elapsed() < Duration::from_secs(20),
                "the helper reports its child"
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        let _ = std::fs::remove_file(&report);
        assert!(
            snapshot().process(Pid::from_u32(child)).is_some(),
            "the child runs"
        );
        helper.kill().expect("kill the helper"); // an abrupt death, like a crash
        let _ = helper.wait();
        let t = Instant::now();
        while snapshot().process(Pid::from_u32(child)).is_some() {
            assert!(
                t.elapsed() < Duration::from_secs(10),
                "the child outlived the contained process"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
