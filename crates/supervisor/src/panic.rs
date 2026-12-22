//! The panic button (record 0003): the first press freezes all work and unloads local models; a second press within
//! ten seconds kills all work. The server stays alive so the user can resume from the app.

use std::time::{Duration, Instant};

/// How long after the first press a second press kills instead of freezing again.
pub const KILL_WINDOW: Duration = Duration::from_secs(10);

/// Where the panic button stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanicState {
    /// Work runs normally.
    Normal,
    /// All work is frozen and local models are unloaded; `since` is the press that froze it.
    Frozen { since: Instant },
    /// All work was killed. Interrupted tasks go back to Pending; the server is still running.
    Killed,
}

/// What the guardian must do after a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanicAction {
    /// Freeze every piece of work Murmuria started and unload local models.
    FreezeAll,
    /// Kill every piece of work Murmuria started (agents, models, browsers, builds, terminals it opened), but not
    /// the server.
    KillAll,
}

/// The panic button's state machine. Time comes from the caller, so it can be tested without waiting.
#[derive(Debug, Clone)]
pub struct Panic {
    state: PanicState,
}

impl Default for Panic {
    fn default() -> Self {
        Self {
            state: PanicState::Normal,
        }
    }
}

impl Panic {
    pub fn state(&self) -> PanicState {
        self.state
    }

    /// A press from the app, the tray or the keyboard shortcut.
    pub fn press(&mut self, now: Instant) -> PanicAction {
        match self.state {
            PanicState::Frozen { since } if now.saturating_duration_since(since) <= KILL_WINDOW => {
                self.state = PanicState::Killed;
                PanicAction::KillAll
            }
            // A press after the window, or after a kill, freezes again: the safe reading of an uncertain press.
            _ => {
                self.state = PanicState::Frozen { since: now };
                PanicAction::FreezeAll
            }
        }
    }

    /// The user resumes from the app.
    pub fn resume(&mut self) {
        self.state = PanicState::Normal;
    }

    pub fn is_active(&self) -> bool {
        self.state != PanicState::Normal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_press_freezes_second_within_ten_seconds_kills() {
        let t = Instant::now();
        let mut p = Panic::default();
        assert_eq!(p.press(t), PanicAction::FreezeAll);
        assert_eq!(p.press(t + Duration::from_secs(9)), PanicAction::KillAll);
        assert_eq!(p.state(), PanicState::Killed);
    }

    #[test]
    fn second_press_after_the_window_freezes_again() {
        let t = Instant::now();
        let mut p = Panic::default();
        p.press(t);
        let later = t + KILL_WINDOW + Duration::from_millis(1);
        assert_eq!(p.press(later), PanicAction::FreezeAll);
        assert_eq!(p.state(), PanicState::Frozen { since: later });
        assert_eq!(
            p.press(later + Duration::from_secs(1)),
            PanicAction::KillAll
        );
    }

    #[test]
    fn exactly_ten_seconds_still_kills() {
        let t = Instant::now();
        let mut p = Panic::default();
        p.press(t);
        assert_eq!(p.press(t + KILL_WINDOW), PanicAction::KillAll);
    }

    #[test]
    fn resume_returns_to_normal_and_a_press_after_a_kill_freezes() {
        let t = Instant::now();
        let mut p = Panic::default();
        p.press(t);
        p.press(t);
        assert_eq!(p.press(t + Duration::from_secs(1)), PanicAction::FreezeAll);
        p.resume();
        assert!(!p.is_active());
    }
}
