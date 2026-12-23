//! The core's own account of what it is doing: a timestamped line when a step of the lead or of a task starts and
//! ends (every Claude CLI call and every git command is one), and a watch on a thread of its own that says which
//! steps were still open when the async runtime stopped running, or when one takes far longer than it should.
//! The lines go to standard error, which the guardian sends to `logs/core.log`.

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The runtime counts as stopped when its heartbeat is this late.
const STALL: Duration = Duration::from_secs(15);
/// A step open this long is named once, in case it never ends.
const SLOW: Duration = Duration::from_secs(60);

static NEXT: AtomicU64 = AtomicU64::new(1);
static OPEN: Mutex<BTreeMap<u64, Open>> = Mutex::new(BTreeMap::new());
/// When the runtime last ran its heartbeat, in milliseconds since [`START`].
static BEAT: AtomicU64 = AtomicU64::new(0);
static START: OnceLock<Instant> = OnceLock::new();

struct Open {
    label: String,
    since: Instant,
    told: bool,
}

fn clock() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn stamp() -> String {
    let now = jiff::ZonedDateTime::now();
    format!(
        "{}.{:03}",
        now.strftime("%Y-%m-%d %H:%M:%S"),
        now.millisecond()
    )
}

fn took(d: Duration) -> String {
    if d < Duration::from_secs(10) {
        format!("{:.2} s", d.as_secs_f64())
    } else {
        format!("{} s", d.as_secs())
    }
}

/// One line in the log. Writing never panics: a core without a log keeps working.
pub fn note(what: impl AsRef<str>) {
    let _ = writeln!(std::io::stderr().lock(), "{} {}", stamp(), what.as_ref());
}

/// A step under way: it says when it starts, and when it ends (dropped) with how long it took.
#[must_use = "the step ends when this is dropped"]
pub struct Step {
    id: u64,
    label: String,
    since: Instant,
}

pub fn step(label: impl Into<String>) -> Step {
    let label = label.into();
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let since = Instant::now();
    note(format!("{label}: start"));
    if let Ok(mut open) = OPEN.lock() {
        open.insert(
            id,
            Open {
                label: label.clone(),
                since,
                told: false,
            },
        );
    }
    Step { id, label, since }
}

impl Step {
    /// Something that happened within the step.
    pub fn say(&self, what: impl AsRef<str>) {
        note(format!("{}: {}", self.label, what.as_ref()));
    }
}

impl Drop for Step {
    fn drop(&mut self) {
        if let Ok(mut open) = OPEN.lock() {
            open.remove(&self.id);
        }
        note(format!(
            "{}: end after {}",
            self.label,
            took(self.since.elapsed())
        ));
    }
}

/// The steps open now, oldest first, each with how long it has been open.
pub fn open_steps() -> Vec<String> {
    OPEN.lock()
        .map(|open| {
            open.values()
                .map(|o| format!("{} (open {})", o.label, took(o.since.elapsed())))
                .collect()
        })
        .unwrap_or_default()
}

/// Steps open longer than `SLOW` that were not named yet; each is named once.
fn newly_slow() -> Vec<String> {
    let Ok(mut open) = OPEN.lock() else {
        return Vec::new();
    };
    open.values_mut()
        .filter(|o| !o.told && o.since.elapsed() >= SLOW)
        .map(|o| {
            o.told = true;
            format!("{} still open after {}", o.label, took(o.since.elapsed()))
        })
        .collect()
}

/// Start the heartbeat on the runtime and the watch on a thread of its own. Call once, from inside the runtime.
pub fn watch() {
    BEAT.store(clock(), Ordering::Relaxed);
    tokio::spawn(async {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            BEAT.store(clock(), Ordering::Relaxed);
        }
    });
    let started = std::thread::Builder::new()
        .name("murmuria-watch".into())
        .spawn(|| {
            let mut stalled = false;
            loop {
                std::thread::sleep(Duration::from_secs(5));
                let late =
                    Duration::from_millis(clock().saturating_sub(BEAT.load(Ordering::Relaxed)));
                if late >= STALL {
                    if !stalled {
                        stalled = true;
                        let open = open_steps();
                        note(format!(
                            "the async runtime has not run for {}; {} steps open:",
                            took(late),
                            open.len()
                        ));
                        for line in open {
                            note(format!("  {line}"));
                        }
                    }
                } else if stalled {
                    stalled = false;
                    note(format!(
                        "the async runtime runs again ({} late)",
                        took(late)
                    ));
                }
                for line in newly_slow() {
                    note(line);
                }
            }
        });
    if let Err(e) = started {
        note(format!("cannot start the watch: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_open_until_it_ends() {
        let label = format!("test step {}", NEXT.load(Ordering::Relaxed));
        let s = step(label.clone());
        s.say("half way");
        assert!(open_steps().iter().any(|l| l.starts_with(&label)));
        drop(s);
        assert!(!open_steps().iter().any(|l| l.starts_with(&label)));
    }

    #[test]
    fn durations_read_well() {
        assert_eq!(took(Duration::from_millis(1234)), "1.23 s");
        assert_eq!(took(Duration::from_secs(75)), "75 s");
    }
}
