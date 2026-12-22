//! Enforcing the usage caps (record 0003). The source of usage is the `runs` table: every agent call, in a task or
//! in the lead's chat, writes its cost there. A window's usage is what all projects spent in it (the last five
//! hours, the last seven days) as a share of that window's budget, a setting with the usual layers. A project is
//! over its cap when that share reaches the cap that applies to it. A budget of 0 means "not measured": only a
//! cap of 0 % (no usage at all for that project) is enforced then.

use serde::Serialize;

use crate::api::{AppState, Store};
use crate::caps;
use crate::db::{Spend, Window};
use crate::settings;

const HOUR: i64 = 3_600_000;

/// How far back a window looks.
pub fn span_ms(window: Window) -> i64 {
    match window {
        Window::Weekly => 7 * 24 * HOUR,
        Window::FiveHour => 5 * HOUR,
    }
}

/// The setting that holds the budget (in US dollars of agent cost) of a window.
pub fn budget_key(window: Window) -> &'static str {
    match window {
        Window::Weekly => "usage.weekly_budget_usd",
        Window::FiveHour => "usage.five_hour_budget_usd",
    }
}

/// A project that reached its cap in a window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Over {
    pub window: Window,
    pub used_pct: f64,
    pub cap_pct: f64,
    /// When enough old usage leaves the window to go under the cap again. None: only a change of the cap or the
    /// budget lets work continue.
    pub resumes_at: Option<i64>,
}

impl Over {
    /// What a paused task keeps as its reason, and the chat notices carry: `cap|window|used|cap|resumes_at`.
    pub fn reason(&self) -> String {
        format!("cap|{}", self.detail())
    }

    pub fn detail(&self) -> String {
        format!(
            "{}|{}|{}|{}",
            self.window.as_str(),
            self.used_pct.floor(),
            self.cap_pct.round(),
            self.resumes_at.unwrap_or(0)
        )
    }
}

/// One window as the panel shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WindowUse {
    pub window: Window,
    pub budget_usd: f64,
    pub used_usd: f64,
    /// None while the window has no budget.
    pub used_pct: Option<f64>,
    pub cap_pct: f64,
    pub over: Option<Over>,
}

/// Pure part: the spending of one window against its budget and cap.
pub fn measure(window: Window, spends: &[Spend], budget: f64, cap_pct: f64, now: i64) -> WindowUse {
    let span = span_ms(window);
    let mut inside: Vec<&Spend> = spends
        .iter()
        .filter(|s| s.started_at > now - span)
        .collect();
    inside.sort_by_key(|s| s.started_at);
    let used = inside.iter().fold(0.0, |a, s| a + s.cost_usd);
    let used_pct = (budget > 0.0).then(|| used / budget * 100.0);
    let over = if cap_pct <= 0.0 {
        Some(Over {
            window,
            used_pct: used_pct.unwrap_or(0.0),
            cap_pct,
            resumes_at: None,
        })
    } else {
        used_pct.filter(|p| *p >= cap_pct).map(|p| {
            // Old runs leave the window one by one: the first exit that drops usage below the cap is the retry.
            let allowed = cap_pct / 100.0 * budget;
            let mut left = used;
            let resumes_at = inside.iter().find_map(|s| {
                left -= s.cost_usd;
                (left < allowed).then_some(s.started_at + span)
            });
            Over {
                window,
                used_pct: p,
                cap_pct,
                resumes_at,
            }
        })
    };
    WindowUse {
        window,
        budget_usd: budget,
        used_usd: used,
        used_pct,
        cap_pct,
        over,
    }
}

/// Both windows for a project, from the stored spending, caps and settings.
pub async fn report<S: Store>(
    st: &AppState<S>,
    project: i64,
    now: i64,
) -> Result<Vec<WindowUse>, sqlx::Error> {
    let events = st.store.usage_events().await?;
    let global = st.store.settings(None).await?;
    let own = st.store.settings(Some(project)).await?;
    let all = settings::effective(&global, &own);
    let mut out = Vec::new();
    for window in [Window::FiveHour, Window::Weekly] {
        let rules = st.store.caps(window).await?;
        let cap = caps::effective(&rules, &events, project, now);
        let budget = all
            .iter()
            .find(|e| e.key == budget_key(window))
            .and_then(|e| e.value.as_f64())
            .unwrap_or(0.0);
        let spends = st.store.spend_since(now - span_ms(window)).await?;
        out.push(measure(window, &spends, budget, cap.pct, now));
    }
    Ok(out)
}

/// The window that stops this project now, if any. When several do, the one that lasts longest.
pub async fn check<S: Store>(st: &AppState<S>, project: i64, now: i64) -> Option<Over> {
    let report = report(st, project, now).await.ok()?;
    report
        .into_iter()
        .filter_map(|w| w.over)
        .max_by_key(|o| o.resumes_at.unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_000_000_000;

    fn spend(ago_h: i64, cost: f64) -> Spend {
        Spend {
            started_at: NOW - ago_h * HOUR,
            cost_usd: cost,
        }
    }

    #[test]
    fn under_the_cap_nothing_stops() {
        let w = measure(Window::FiveHour, &[spend(1, 2.0)], 10.0, 50.0, NOW);
        assert_eq!(w.used_pct, Some(20.0));
        assert!(w.over.is_none());
    }

    #[test]
    fn reaching_the_cap_stops_and_names_when_old_usage_leaves() {
        // 10 $ budget, cap 50 %: 3 $ four hours ago and 3 $ one hour ago make 60 %.
        let spends = [spend(4, 3.0), spend(1, 3.0)];
        let w = measure(Window::FiveHour, &spends, 10.0, 50.0, NOW);
        let over = w.over.expect("over the cap");
        assert_eq!(over.used_pct, 60.0);
        // The older run leaves the five-hour window one hour from now; 30 % is under the cap.
        assert_eq!(over.resumes_at, Some(NOW + HOUR));
        // Right at the cap counts as reached.
        let exact = measure(Window::FiveHour, &[spend(1, 5.0)], 10.0, 50.0, NOW);
        assert!(exact.over.is_some());
    }

    #[test]
    fn usage_older_than_the_window_does_not_count() {
        let w = measure(Window::FiveHour, &[spend(6, 9.0)], 10.0, 50.0, NOW);
        assert_eq!(w.used_usd, 0.0);
        assert!(w.over.is_none());
        let week = measure(Window::Weekly, &[spend(6, 9.0)], 10.0, 50.0, NOW);
        assert!(week.over.is_some());
    }

    #[test]
    fn without_a_budget_only_a_zero_cap_stops() {
        let spends = [spend(1, 100.0)];
        let w = measure(Window::Weekly, &spends, 0.0, 10.0, NOW);
        assert_eq!((w.used_pct, w.over), (None, None));
        let zero = measure(Window::Weekly, &spends, 0.0, 0.0, NOW);
        let over = zero.over.expect("a 0 % cap always stops");
        assert_eq!(over.resumes_at, None);
    }

    #[test]
    fn the_reason_carries_window_usage_cap_and_retry() {
        let o = Over {
            window: Window::Weekly,
            used_pct: 83.7,
            cap_pct: 60.0,
            resumes_at: Some(5),
        };
        assert_eq!(o.reason(), "cap|weekly|83|60|5");
    }
}
