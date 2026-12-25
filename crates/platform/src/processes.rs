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

/// The memory these processes hold together, in bytes.
pub fn memory_of(pids: &[u32]) -> u64 {
    let pids: Vec<Pid> = pids.iter().map(|p| Pid::from_u32(*p)).collect();
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        false,
        ProcessRefreshKind::nothing().with_memory(),
    );
    pids.iter()
        .filter_map(|p| sys.process(*p))
        .map(|p| p.memory())
        .sum()
}

/// The processes whose parent is `pid`.
pub fn children(pid: u32) -> Vec<u32> {
    let sys = snapshot();
    sys.processes()
        .iter()
        .filter(|(_, p)| p.parent().map(|q| q.as_u32()) == Some(pid))
        .map(|(c, _)| c.as_u32())
        .collect()
}

/// Freeze (suspend) every process in `pids` except the current one. Returns how many were frozen. Frozen
/// processes keep their memory and state, and carry on where they were when resumed.
pub fn freeze(pids: &[u32]) -> usize {
    suspend_or_resume(pids, true)
}

/// Resume processes frozen by [`freeze`], however many times they were frozen. Returns how many were resumed.
pub fn resume(pids: &[u32]) -> usize {
    suspend_or_resume(pids, false)
}

#[cfg(not(windows))]
fn suspend_or_resume(pids: &[u32], suspend: bool) -> usize {
    use sysinfo::Signal;
    let sys = snapshot();
    let me = std::process::id();
    let signal = if suspend {
        Signal::Stop
    } else {
        Signal::Continue
    };
    pids.iter()
        .filter(|p| **p != me)
        .filter_map(|p| sys.process(Pid::from_u32(*p)))
        .filter(|p| p.kill_with(signal) == Some(true))
        .count()
}

#[cfg(windows)]
fn suspend_or_resume(pids: &[u32], suspend: bool) -> usize {
    let me = std::process::id();
    let pids: Vec<u32> = pids.iter().copied().filter(|p| *p != me).collect();
    win::each_thread(&pids, suspend).len()
}

/// Windows has no call to suspend a whole process, so every thread of it is suspended through the documented
/// thread API. This is the only unsafe code in Murmuria: each call is a plain Win32 call on a handle this module
/// opens and closes itself.
#[cfg(windows)]
#[allow(unsafe_code)]
mod win {
    use std::collections::HashSet;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows::Win32::System::Threading::{
        OpenThread, ResumeThread, SuspendThread, THREAD_SUSPEND_RESUME,
    };

    /// Suspend, or fully resume, every thread of the given processes. Returns the processes it reached.
    pub fn each_thread(pids: &[u32], suspend: bool) -> HashSet<u32> {
        let mut reached = HashSet::new();
        if pids.is_empty() {
            return reached;
        }
        // SAFETY: creates a snapshot handle that is closed at the end of this function.
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
            return reached;
        };
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        // SAFETY: `entry` is a properly sized THREADENTRY32 that the call fills in.
        let mut more = unsafe { Thread32First(snap, &mut entry) }.is_ok();
        while more {
            if pids.contains(&entry.th32OwnerProcessID) {
                // SAFETY: opens a handle to one thread, used only for its suspend count and closed right after.
                if let Ok(thread) =
                    unsafe { OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) }
                {
                    let ok = if suspend {
                        // SAFETY: raises the thread's suspend count by one; `thread` is a valid handle.
                        (unsafe { SuspendThread(thread) }) != u32::MAX
                    } else {
                        // Resume until the count reaches zero, in case it was frozen more than once.
                        let mut ok = false;
                        // SAFETY: lowers the thread's suspend count by one; `thread` is a valid handle.
                        while let previous @ 0..=0xFFFF_FFFE = unsafe { ResumeThread(thread) } {
                            ok = true;
                            if previous <= 1 {
                                break;
                            }
                        }
                        ok
                    };
                    if ok {
                        reached.insert(entry.th32OwnerProcessID);
                    }
                    // SAFETY: closes the handle opened above, once.
                    let _ = unsafe { CloseHandle(thread) };
                }
            }
            // SAFETY: same snapshot and entry as above.
            more = unsafe { Thread32Next(snap, &mut entry) }.is_ok();
        }
        // SAFETY: closes the snapshot handle, once.
        let _ = unsafe { CloseHandle(snap) };
        reached
    }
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

    /// A child that prints a line about every second until killed.
    fn ticking_child() -> Child {
        #[cfg(windows)]
        let mut c = Command::new("ping");
        #[cfg(windows)]
        c.args(["-n", "60", "127.0.0.1"]);
        #[cfg(not(windows))]
        let mut c = Command::new("sh");
        #[cfg(not(windows))]
        c.args(["-c", "while true; do echo tick; sleep 0.3; done"]);
        c.stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn")
    }

    #[test]
    fn a_frozen_child_stops_and_carries_on_when_resumed() {
        use std::io::{BufRead, BufReader};
        use std::sync::mpsc;
        let mut child = ticking_child();
        let out = child.stdout.take().expect("stdout");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if !line.trim().is_empty() && tx.send(()).is_err() {
                    break;
                }
            }
        });
        rx.recv_timeout(Duration::from_secs(10)).expect("it ticks");
        assert_eq!(
            children(std::process::id())
                .iter()
                .filter(|p| **p == child.id())
                .count(),
            1
        );
        assert_eq!(freeze(&[child.id()]), 1);
        std::thread::sleep(Duration::from_millis(500)); // lines already on their way
        while rx.try_recv().is_ok() {}
        assert!(
            rx.recv_timeout(Duration::from_millis(2500)).is_err(),
            "a frozen child printed"
        );
        assert_eq!(resume(&[child.id()]), 1);
        rx.recv_timeout(Duration::from_secs(5))
            .expect("it ticks again after resume");
        let _ = child.kill();
        let _ = child.wait();
    }
}
