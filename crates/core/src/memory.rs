//! Room to build. The guardian keeps part of the memory for the user and stops heavy work when it runs short (record
//! 0003). The core looks at the same reserve before it starts work that builds: that work waits in the queue until
//! there is room, while what only talks to a model in the cloud goes on. Work the guardian did stop goes back to the
//! queue instead of blocking its task.

use murmuria_supervisor::resources::{GIB, Memory, Mode, reserve};
use std::sync::atomic::{AtomicI64, Ordering};

/// What a build needs on top of the user's reserve before it starts.
pub const ROOM: u64 = 2 * GIB;

/// How long after memory was last short a stopped call counts as stopped by the guardian: it freezes the work first
/// and ends it about eleven minutes later.
const SHORT_FOR: i64 = 15 * 60_000;

/// The reason a task that waits for memory carries.
pub const REASON: &str = "memory";

type Read = dyn Fn() -> Option<Memory> + Send + Sync;

/// Reads the computer's memory and remembers when it was last short.
pub struct Watch {
    read: Box<Read>,
    short_at: AtomicI64,
}

impl Watch {
    pub fn new(read: impl Fn() -> Option<Memory> + Send + Sync + 'static) -> Self {
        Self {
            read: Box::new(read),
            short_at: AtomicI64::new(i64::MIN),
        }
    }

    /// Never short: nothing waits.
    pub fn off() -> Self {
        Self::new(|| None)
    }

    /// This computer's memory.
    pub fn system() -> Self {
        Self::new(|| Some(murmuria_supervisor::read_memory()))
    }

    /// Whether work that builds can start now.
    pub fn room(&self, now: i64) -> bool {
        let Some(m) = (self.read)() else {
            return true;
        };
        let keep = reserve(m.total, Mode::Normal);
        if m.available < keep {
            self.short_at.store(now, Ordering::Relaxed);
        }
        m.available >= keep.saturating_add(ROOM)
    }

    /// Whether memory is short, or was a moment ago.
    pub fn was_short(&self, now: i64) -> bool {
        self.room(now);
        now.saturating_sub(self.short_at.load(Ordering::Relaxed)) < SHORT_FOR
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn builds_start_with_room_above_the_reserve_and_a_shortage_is_remembered_for_a_while() {
        let free = Arc::new(AtomicU64::new(12 * GIB));
        let now_free = free.clone();
        let w = Watch::new(move || {
            Some(Memory {
                total: 32 * GIB,
                available: now_free.load(Ordering::Relaxed),
            })
        });
        assert!(w.room(0) && !w.was_short(0));
        // Above the reserve of 8 GB, without room for a build: it waits, and nothing was short.
        free.store(9 * GIB, Ordering::Relaxed);
        assert!(!w.room(1) && !w.was_short(1));
        free.store(7 * GIB, Ordering::Relaxed);
        assert!(!w.room(2) && w.was_short(2));
        free.store(12 * GIB, Ordering::Relaxed);
        assert!(w.room(3) && w.was_short(3));
        assert!(!w.was_short(2 + SHORT_FOR));
        assert!(Watch::off().room(0) && !Watch::off().was_short(0));
    }
}
