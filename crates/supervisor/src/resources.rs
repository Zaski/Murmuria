//! The resource guard (record 0003). Murmuria always leaves the user max(4 GB, 25 % of RAM), or 1 GB in "full power"
//! mode. While memory is short it freezes the most recent work and checks again, waiting longer each time (1 minute
//! up to 10). When memory comes back, the work it froze resumes by itself. If there is nothing left to freeze it warns
//! the user and waits; only when the warning goes unanswered for a while does it kill the most recent work, one piece
//! at a time, so as little as possible is lost and everything stays resumable. Light work (an agent that only talks to
//! a model in the cloud) goes on: stopping it gives nothing back.

use std::time::{Duration, Instant};

pub const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

/// The first wait before checking again while memory is short, and the longest.
pub const FIRST_DELAY: Duration = Duration::from_secs(60);
pub const MAX_DELAY: Duration = Duration::from_secs(600);
/// How long an unanswered warning waits before the guard kills: the user may be away or unable to answer.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(600);
/// Memory must exceed the reserve by this much before frozen work resumes, so it does not flap.
pub const RESUME_MARGIN: u64 = 512 * MIB;
/// Work that holds less than this is light: the guard leaves it alone.
pub const LIGHT: u64 = 768 * MIB;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
    /// The user asked for everything; the guard still keeps 1 GB.
    FullPower,
}

/// Memory always left for the user, in bytes.
pub fn reserve(total: u64, mode: Mode) -> u64 {
    match mode {
        Mode::Normal => (4 * GIB).max(total / 4),
        Mode::FullPower => GIB,
    }
}

/// A memory reading, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
}

/// A piece of running work as the guard sees it: the core owns what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Work {
    pub id: u64,
    pub started: Instant,
    /// The memory it holds, with everything below it.
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardAction {
    /// Freeze this piece of work.
    Freeze(u64),
    /// Memory came back: resume everything the guard froze.
    Resume(Vec<u64>),
    /// Nothing left to freeze and memory is still short: tell the user and wait.
    Warn,
    /// The warning went unanswered: kill this piece of work (the most recent), keeping it resumable.
    Kill(u64),
}

#[derive(Debug, Clone)]
pub struct ResourceGuard {
    pub mode: Mode,
    frozen: Vec<u64>,
    delay: Duration,
    next_check: Option<Instant>,
    warned_at: Option<Instant>,
}

impl Default for ResourceGuard {
    fn default() -> Self {
        Self {
            mode: Mode::Normal,
            frozen: Vec::new(),
            delay: FIRST_DELAY,
            next_check: None,
            warned_at: None,
        }
    }
}

impl ResourceGuard {
    /// What the guard froze and has not resumed yet.
    pub fn frozen(&self) -> &[u64] {
        &self.frozen
    }

    pub fn is_warning(&self) -> bool {
        self.warned_at.is_some()
    }

    /// The user answered the warning by choosing to wait: the kill countdown starts again.
    pub fn postpone(&mut self, now: Instant) {
        if self.warned_at.is_some() {
            self.warned_at = Some(now);
        }
    }

    /// One check. `work` is the running work, frozen or not; the guard picks by start time.
    pub fn check(&mut self, now: Instant, mem: Memory, work: &[Work]) -> Vec<GuardAction> {
        let need = reserve(mem.total, self.mode);
        self.frozen.retain(|id| work.iter().any(|w| w.id == *id));
        // What is frozen stays the guard's, however little it holds by now.
        let work: Vec<Work> = work
            .iter()
            .filter(|w| w.bytes >= LIGHT || self.frozen.contains(&w.id))
            .copied()
            .collect();
        if work.is_empty() {
            self.delay = FIRST_DELAY;
            self.next_check = None;
            self.warned_at = None;
            return Vec::new();
        }
        if mem.available >= need.saturating_add(RESUME_MARGIN)
            || (mem.available >= need && self.frozen.is_empty())
        {
            self.delay = FIRST_DELAY;
            self.next_check = None;
            self.warned_at = None;
            return if self.frozen.is_empty() {
                Vec::new()
            } else {
                vec![GuardAction::Resume(std::mem::take(&mut self.frozen))]
            };
        }
        if mem.available >= need {
            return Vec::new(); // between the reserve and the margin: hold
        }
        if self.next_check.is_some_and(|t| now < t) {
            return Vec::new();
        }
        let newest = |pred: &dyn Fn(&Work) -> bool| {
            work.iter()
                .filter(|w| pred(w))
                .max_by_key(|w| w.started)
                .map(|w| w.id)
        };
        let action = if let Some(id) = newest(&|w| !self.frozen.contains(&w.id)) {
            self.frozen.push(id);
            GuardAction::Freeze(id)
        } else {
            match self.warned_at {
                None => {
                    self.warned_at = Some(now);
                    GuardAction::Warn
                }
                Some(at) if now.saturating_duration_since(at) >= ANSWER_TIMEOUT => {
                    match newest(&|_| true) {
                        Some(id) => {
                            self.frozen.retain(|f| *f != id);
                            GuardAction::Kill(id)
                        }
                        None => return Vec::new(),
                    }
                }
                Some(_) => return Vec::new(),
            }
        };
        self.next_check = Some(now + self.delay);
        self.delay = (self.delay * 2).min(MAX_DELAY);
        vec![action]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    fn mem(total_gib: u64, available_gib: f64) -> Memory {
        Memory {
            total: total_gib * GIB,
            available: (available_gib * GIB as f64) as u64,
        }
    }

    fn heavy(id: u64, started: Instant) -> Work {
        Work {
            id,
            started,
            bytes: 2 * GIB,
        }
    }

    fn work(t: Instant) -> Vec<Work> {
        (1..=3).map(|i| heavy(i, t + S * i as u32)).collect()
    }

    #[test]
    fn reserve_is_four_gib_or_a_quarter_and_one_gib_in_full_power() {
        assert_eq!(reserve(8 * GIB, Mode::Normal), 4 * GIB);
        assert_eq!(reserve(64 * GIB, Mode::Normal), 16 * GIB);
        assert_eq!(reserve(64 * GIB, Mode::FullPower), GIB);
    }

    #[test]
    fn plenty_of_memory_does_nothing() {
        let t = Instant::now();
        assert!(
            ResourceGuard::default()
                .check(t, mem(32, 20.0), &work(t))
                .is_empty()
        );
    }

    #[test]
    fn light_work_goes_on_while_memory_is_short() {
        let t = Instant::now();
        let light = Work {
            bytes: 200 * MIB,
            ..heavy(9, t + 9 * S)
        };
        let mut g = ResourceGuard::default();
        assert!(g.check(t, mem(32, 2.0), &[light]).is_empty());
        assert!(!g.is_warning(), "nothing to freeze and nothing to warn of");
        let both = [heavy(1, t), light];
        assert_eq!(
            g.check(t + S, mem(32, 2.0), &both),
            vec![GuardAction::Freeze(1)],
            "the heavy one, though it is older"
        );
        // Frozen work may hold little by the time memory is back: it still resumes.
        let shrunk = [
            Work {
                bytes: 50 * MIB,
                ..heavy(1, t)
            },
            light,
        ];
        assert_eq!(
            g.check(t + 2 * S, mem(32, 12.0), &shrunk),
            vec![GuardAction::Resume(vec![1])]
        );
    }

    #[test]
    fn short_memory_freezes_newest_first_and_waits_longer_each_time() {
        let t = Instant::now();
        let w = work(t);
        let mut g = ResourceGuard::default();
        assert_eq!(g.check(t, mem(32, 2.0), &w), vec![GuardAction::Freeze(3)]);
        assert!(
            g.check(t + 59 * S, mem(32, 2.0), &w).is_empty(),
            "waits 1 minute"
        );
        assert_eq!(
            g.check(t + 60 * S, mem(32, 2.0), &w),
            vec![GuardAction::Freeze(2)]
        );
        assert!(
            g.check(t + 60 * S + 119 * S, mem(32, 2.0), &w).is_empty(),
            "then 2 minutes"
        );
        assert_eq!(
            g.check(t + 180 * S, mem(32, 2.0), &w),
            vec![GuardAction::Freeze(1)]
        );
        assert_eq!(g.frozen(), &[3, 2, 1]);
    }

    #[test]
    fn memory_back_resumes_what_the_guard_froze_with_a_margin() {
        let t = Instant::now();
        let w = work(t);
        let mut g = ResourceGuard::default();
        g.check(t, mem(32, 2.0), &w);
        assert!(
            g.check(t + 600 * S, mem(32, 8.2), &w).is_empty(),
            "above the reserve but inside the margin: hold"
        );
        assert_eq!(
            g.check(t + 601 * S, mem(32, 9.0), &w),
            vec![GuardAction::Resume(vec![3])]
        );
        assert!(g.frozen().is_empty());
    }

    #[test]
    fn nothing_left_to_freeze_warns_then_kills_newest_after_no_answer() {
        let t = Instant::now();
        let w = vec![heavy(7, t), heavy(8, t + S)];
        let mut g = ResourceGuard::default();
        g.check(t, mem(32, 1.0), &w);
        g.check(t + 60 * S, mem(32, 1.0), &w);
        let warn_at = t + 180 * S;
        assert_eq!(g.check(warn_at, mem(32, 1.0), &w), vec![GuardAction::Warn]);
        assert!(g.is_warning());
        assert!(
            g.check(warn_at + 400 * S, mem(32, 1.0), &w).is_empty(),
            "no kill before the answer timeout"
        );
        assert_eq!(
            g.check(warn_at + ANSWER_TIMEOUT, mem(32, 1.0), &w),
            vec![GuardAction::Kill(8)]
        );
    }

    #[test]
    fn postponing_the_warning_restarts_the_countdown() {
        let t = Instant::now();
        let w = vec![heavy(1, t)];
        let mut g = ResourceGuard::default();
        g.check(t, mem(32, 1.0), &w);
        g.check(t + 60 * S, mem(32, 1.0), &w); // warn
        g.postpone(t + 500 * S);
        assert!(
            g.check(t + 60 * S + ANSWER_TIMEOUT, mem(32, 1.0), &w)
                .is_empty()
        );
        assert_eq!(
            g.check(t + 500 * S + ANSWER_TIMEOUT, mem(32, 1.0), &w),
            vec![GuardAction::Kill(1)]
        );
    }

    #[test]
    fn delay_never_exceeds_ten_minutes_and_finished_work_is_forgotten() {
        let t = Instant::now();
        let mut g = ResourceGuard::default();
        let mut now = t;
        for i in 0..8u64 {
            let w: Vec<Work> = (0..=i).map(|j| heavy(j, t + S * j as u32)).collect();
            now += MAX_DELAY;
            g.check(now, mem(32, 1.0), &w);
        }
        assert!(g.delay <= MAX_DELAY);
        g.check(now + MAX_DELAY, mem(32, 1.0), &[]);
        assert!(
            g.frozen().is_empty(),
            "work that ended is dropped from the frozen list"
        );
    }
}
