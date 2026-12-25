//! Enforcing the usage caps (record 0003). The source of usage is the `runs` table: every agent call, in a task or
//! in the lead's chat, writes its cost there. A window's usage is what all projects spent in it (the last five
//! hours, the last seven days) as a share of that window's budget, a setting with the usual layers. A project is
//! over its cap when that share reaches the cap that applies to it. A budget of 0 means "not measured": only a
//! cap of 0 % (no usage at all for that project) is enforced then.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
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
    /// What this project itself spent in the window.
    pub project_usd: f64,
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
        project_usd: 0.0,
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
        let mut used = measure(window, &spends, budget, cap.pct, now);
        used.project_usd = spends
            .iter()
            .filter(|s| s.project_id == project)
            .map(|s| s.cost_usd)
            .sum();
        out.push(used);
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

/// A provider's own limit (the account's five-hour or weekly one), as its CLI reported it. While it lasts no agent
/// of that provider starts: the lead waits and tasks pause until it lifts.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProviderLimit {
    pub provider: String,
    /// When it lifts (ms). When the provider does not say, a guess ten minutes ahead.
    pub until: i64,
    /// Whether `until` is the provider's own word.
    pub known: bool,
    pub text: String,
    pub since: i64,
}

pub type Limits = Arc<Mutex<HashMap<String, ProviderLimit>>>;

/// Note a limit the provider reported. True when it is news: no limit of that provider was in force.
pub fn hit(limits: &Limits, provider: &str, text: &str, now: i64) -> (ProviderLimit, bool) {
    let at = crate::claude::resets_at(text, now).filter(|t| *t > now);
    let mut clean = text.trim();
    // The CLI prefixes the subtype in quotes ("success", "error"): not part of what it says.
    if let Some(rest) = clean.strip_prefix('"')
        && let Some((_, after)) = rest.split_once('"')
    {
        clean = after.trim();
    }
    let limit = ProviderLimit {
        provider: provider.to_owned(),
        until: at.unwrap_or(now + 10 * 60_000),
        known: at.is_some(),
        text: clean.chars().take(300).collect(),
        since: now,
    };
    let Ok(mut map) = limits.lock() else {
        return (limit, true);
    };
    let current = map.get(provider).filter(|old| old.until > now).cloned();
    match current {
        None => {
            map.insert(provider.to_owned(), limit.clone());
            (limit, true)
        }
        // The provider's own time beats a guess.
        Some(old) if limit.known && !old.known => {
            let better = ProviderLimit {
                since: old.since,
                ..limit
            };
            map.insert(provider.to_owned(), better.clone());
            (better, false)
        }
        Some(old) => (old, false),
    }
}

/// What passes after a limit's own time before anything counts on it being gone. The queue and what the limit cut short
/// share it, so the task that was cut is there to be claimed when the queue opens and no other one takes its place.
pub const LIFT_MARGIN: i64 = 15_000;

/// The provider's limit in force now, if any.
pub fn active(limits: &Limits, provider: &str, now: i64) -> Option<ProviderLimit> {
    limits
        .lock()
        .ok()?
        .get(provider)
        .filter(|l| l.until + LIFT_MARGIN > now)
        .cloned()
}

// ---- What the work cost ---------------------------------------------------------------------------------------

/// What a set of runs added up to. The cost is the one stored with each run: nothing asks the provider again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow)]
pub struct UsageTotals {
    pub runs: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tokens_cache: i64,
    pub cost_usd: f64,
    pub duration_ms: i64,
}

impl UsageTotals {
    fn add(&mut self, o: &UsageTotals) {
        self.runs += o.runs;
        self.tokens_in += o.tokens_in;
        self.tokens_out += o.tokens_out;
        self.tokens_cache += o.tokens_cache;
        self.cost_usd += o.cost_usd;
        self.duration_ms += o.duration_ms;
    }
}

/// The runs of one role on one task (no task: the lead's chat, or a task that was deleted), already summed.
#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct UsageRow {
    pub role: String,
    pub task_id: Option<i64>,
    #[sqlx(flatten)]
    pub totals: UsageTotals,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RoleUsage {
    pub role: String,
    #[serde(flatten)]
    pub totals: UsageTotals,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TaskUsage {
    pub task_id: i64,
    pub title: String,
    #[serde(flatten)]
    pub totals: UsageTotals,
}

/// One run on its own: when it started and what it cost (`runs` is 1), with or without a task.
#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct UsagePoint {
    pub started_at: i64,
    #[sqlx(flatten)]
    pub totals: UsageTotals,
}

/// The size of the buckets of a usage series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Hour,
    Day,
}

/// What the runs started in `[start, end)` added up to. A bucket at either end of a range may be shorter than its
/// step: it is clipped to the range.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsageBucket {
    pub start: i64,
    pub end: i64,
    #[serde(flatten)]
    pub totals: UsageTotals,
}

const DAY: i64 = 24 * HOUR;

/// The longest span a series still draws by the hour; longer ones go by the day.
pub const HOURLY_UP_TO: i64 = 2 * DAY;

/// Adds up summed rows into one set of totals.
pub fn add_up(rows: &[UsageRow]) -> UsageTotals {
    rows.iter().fold(UsageTotals::default(), |mut sum, r| {
        sum.add(&r.totals);
        sum
    })
}

/// The edge of `at`'s local hour or day: the latest edge at or before it.
fn floor_edge(at: i64, step: Step, tz: &TimeZone) -> i64 {
    match step {
        Step::Hour => {
            let off = jiff::Timestamp::from_millisecond(at)
                .map(|ts| i64::from(tz.to_offset(ts).seconds()) * 1000)
                .unwrap_or(0);
            (at + off).div_euclid(HOUR) * HOUR - off
        }
        Step::Day => local_midnight(at, tz, false).unwrap_or(at.div_euclid(DAY) * DAY),
    }
}

/// The first edge strictly after `at`.
fn next_edge(at: i64, step: Step, tz: &TimeZone) -> i64 {
    match step {
        Step::Hour => floor_edge(at, step, tz) + HOUR,
        Step::Day => local_midnight(at, tz, true).unwrap_or(at.div_euclid(DAY) * DAY + DAY),
    }
}

/// The start of `at`'s local date, or of the date after it.
fn local_midnight(at: i64, tz: &TimeZone, next: bool) -> Option<i64> {
    let here = jiff::Timestamp::from_millisecond(at)
        .ok()?
        .to_zoned_datetime(tz.clone());
    let date = if next {
        here.date().tomorrow().ok()?
    } else {
        here.date()
    };
    Some(
        date.at(0, 0, 0, 0)
            .to_zoned_datetime(tz.clone())
            .ok()?
            .timestamp()
            .as_millisecond(),
    )
}

/// Pure part: the runs spread over local clock hours (spans up to `HOURLY_UP_TO`) or local days (longer spans), from
/// `from` (included) to `end` (excluded), with zeros where nothing ran. Without `from` the series starts at the
/// hour or day of the earliest run; with no runs either it is empty. The first and last buckets are clipped to the
/// range, so `from` counts and `end` does not, as for the totals.
pub fn series(
    points: &[UsagePoint],
    from: Option<i64>,
    end: i64,
    tz: &TimeZone,
) -> (Step, Vec<UsageBucket>) {
    let Some(start) = from.or_else(|| points.iter().map(|p| p.started_at).min()) else {
        return (Step::Day, Vec::new());
    };
    if start >= end {
        return (Step::Hour, Vec::new());
    }
    let step = if end.saturating_sub(start) <= HOURLY_UP_TO {
        Step::Hour
    } else {
        Step::Day
    };
    let mut edge = if from.is_some() {
        start
    } else {
        floor_edge(start, step, tz)
    };
    let mut buckets = Vec::new();
    while edge < end {
        let next = next_edge(edge, step, tz).min(end);
        if next <= edge {
            break;
        }
        buckets.push(UsageBucket {
            start: edge,
            end: next,
            totals: UsageTotals::default(),
        });
        edge = next;
    }
    for p in points {
        let i = buckets.partition_point(|b| b.end <= p.started_at);
        if let Some(b) = buckets.get_mut(i)
            && b.start <= p.started_at
        {
            b.totals.add(&p.totals);
        }
    }
    (step, buckets)
}

/// A project's usage over a time range: the totals, by role and by task, and how it moved over the range.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsageSummary {
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub totals: UsageTotals,
    pub by_role: Vec<RoleUsage>,
    pub by_task: Vec<TaskUsage>,
    /// Whether `series` goes by the hour or by the day.
    pub step: Step,
    /// The range in local hours or days, oldest first, with zeros where nothing ran.
    pub series: Vec<UsageBucket>,
    /// The totals of the period of the same length right before `from`; None without `from`. Filled by the API
    /// handler.
    pub previous: Option<UsageTotals>,
}

/// Pure part: spreads the summed rows into totals, by role and by task, the costliest first (ties by role or id).
/// Runs without a task count in the totals and by role, never by task, so the roles always add up to the totals.
/// The runs one by one (`points`) make the series up to `to`, or up to `now` when `to` is open.
pub fn summarize(
    rows: &[UsageRow],
    points: &[UsagePoint],
    titles: &HashMap<i64, String>,
    from: Option<i64>,
    to: Option<i64>,
    now: i64,
    tz: &TimeZone,
) -> UsageSummary {
    let mut totals = UsageTotals::default();
    let mut roles: HashMap<&str, UsageTotals> = HashMap::new();
    let mut tasks: HashMap<i64, UsageTotals> = HashMap::new();
    for r in rows {
        totals.add(&r.totals);
        roles.entry(&r.role).or_default().add(&r.totals);
        if let Some(t) = r.task_id {
            tasks.entry(t).or_default().add(&r.totals);
        }
    }
    let mut by_role: Vec<RoleUsage> = roles
        .into_iter()
        .map(|(role, totals)| RoleUsage {
            role: role.to_owned(),
            totals,
        })
        .collect();
    by_role.sort_by(|a, b| {
        b.totals
            .cost_usd
            .total_cmp(&a.totals.cost_usd)
            .then_with(|| a.role.cmp(&b.role))
    });
    let mut by_task: Vec<TaskUsage> = tasks
        .into_iter()
        .map(|(task_id, totals)| TaskUsage {
            task_id,
            title: titles.get(&task_id).cloned().unwrap_or_default(),
            totals,
        })
        .collect();
    by_task.sort_by(|a, b| {
        b.totals
            .cost_usd
            .total_cmp(&a.totals.cost_usd)
            .then_with(|| a.task_id.cmp(&b.task_id))
    });
    let (step, series) = series(points, from, to.unwrap_or(now), tz);
    UsageSummary {
        from,
        to,
        totals,
        by_role,
        by_task,
        step,
        series,
        previous: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(role: &str, task: Option<i64>, tokens_in: i64, cost: f64) -> UsageRow {
        UsageRow {
            role: role.into(),
            task_id: task,
            totals: UsageTotals {
                runs: 1,
                tokens_in,
                tokens_out: tokens_in * 2,
                tokens_cache: 1,
                cost_usd: cost,
                duration_ms: 100,
            },
        }
    }

    #[test]
    fn a_summary_adds_up_by_role_and_by_task() {
        let rows = [
            row("starling", Some(1), 10, 0.5),
            row("head_review", Some(1), 20, 0.25),
            row("starling", Some(2), 30, 2.0),
            row("lead", None, 40, 1.0),
        ];
        let titles = HashMap::from([(1, "Logo".to_owned()), (2, "Site".to_owned())]);
        let s = summarize(&rows, &[], &titles, Some(5), None, 0, &TimeZone::UTC);
        assert_eq!((s.from, s.to), (Some(5), None));
        assert_eq!(
            s.totals,
            UsageTotals {
                runs: 4,
                tokens_in: 100,
                tokens_out: 200,
                tokens_cache: 4,
                cost_usd: 3.75,
                duration_ms: 400,
            }
        );
        // The costliest first.
        let roles: Vec<(&str, f64, i64)> = s
            .by_role
            .iter()
            .map(|r| (r.role.as_str(), r.totals.cost_usd, r.totals.runs))
            .collect();
        assert_eq!(
            roles,
            [
                ("starling", 2.5, 2),
                ("lead", 1.0, 1),
                ("head_review", 0.25, 1)
            ]
        );
        let mut sum = UsageTotals::default();
        s.by_role.iter().for_each(|r| sum.add(&r.totals));
        assert_eq!(sum, s.totals, "the roles add up to the totals");
        // The lead's run has no task: it is not in by_task.
        let tasks: Vec<(i64, &str, f64, i64)> = s
            .by_task
            .iter()
            .map(|t| {
                (
                    t.task_id,
                    t.title.as_str(),
                    t.totals.cost_usd,
                    t.totals.tokens_in,
                )
            })
            .collect();
        assert_eq!(tasks, [(2, "Site", 2.0, 30), (1, "Logo", 0.75, 30)]);
    }

    #[test]
    fn ties_go_by_role_and_by_id_and_nothing_gives_zeros() {
        let rows = [row("tester", Some(9), 1, 0.5), row("head", Some(3), 1, 0.5)];
        let s = summarize(&rows, &[], &HashMap::new(), None, None, 0, &TimeZone::UTC);
        let roles: Vec<&str> = s.by_role.iter().map(|r| r.role.as_str()).collect();
        assert_eq!(roles, ["head", "tester"]);
        let ids: Vec<i64> = s.by_task.iter().map(|t| t.task_id).collect();
        assert_eq!(ids, [3, 9]);
        assert_eq!(s.by_task[0].title, "", "a task without a title");

        let empty = summarize(&[], &[], &HashMap::new(), None, None, 0, &TimeZone::UTC);
        assert_eq!(empty.totals, UsageTotals::default());
        assert!(empty.by_role.is_empty() && empty.by_task.is_empty());
    }

    #[test]
    fn a_provider_limit_is_news_once_and_lifts_on_time() {
        let limits = Limits::default();
        let text = "\"success\" You've hit your 5-hour limit · resets 1:10am (Europe/Madrid)";
        let (first, news) = hit(&limits, "claude", text, NOW);
        assert!(news && first.known && first.until > NOW);
        assert_eq!(
            first.text,
            "You've hit your 5-hour limit · resets 1:10am (Europe/Madrid)"
        );
        let (_, again) = hit(&limits, "claude", text, NOW + 1000);
        assert!(!again, "the same limit is not news twice");
        assert!(active(&limits, "claude", NOW + 1000).is_some());
        assert!(
            active(&limits, "claude", first.until).is_some(),
            "the queue opens no sooner than the tasks the limit cut"
        );
        assert!(active(&limits, "claude", first.until + LIFT_MARGIN).is_none());
        let (guess, news) = hit(&limits, "other", "rate limit", NOW);
        assert!(news && !guess.known);
        assert_eq!(guess.until, NOW + 10 * 60_000);
    }

    const NOW: i64 = 1_798_000_000_000;

    fn spend(ago_h: i64, cost: f64) -> Spend {
        Spend {
            project_id: 1,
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

    /// 2026-12-23 00:00 UTC.
    const T0: i64 = 1_797_984_000_000;

    fn point(at: i64) -> UsagePoint {
        UsagePoint {
            started_at: at,
            totals: UsageTotals {
                runs: 1,
                tokens_in: 10,
                tokens_out: 5,
                tokens_cache: 1,
                cost_usd: 0.5,
                duration_ms: 100,
            },
        }
    }

    fn runs(buckets: &[UsageBucket]) -> Vec<i64> {
        buckets.iter().map(|b| b.totals.runs).collect()
    }

    #[test]
    fn the_series_is_hourly_up_to_two_days_and_daily_beyond() {
        let end = T0 + 2 * DAY;
        let (step, hours) = series(&[], Some(T0), end, &TimeZone::UTC);
        assert_eq!(step, Step::Hour);
        assert_eq!(hours.len(), 48);
        assert_eq!((hours[0].start, hours[47].end), (T0, end));
        assert!(hours.windows(2).all(|w| w[0].end == w[1].start));
        assert!(hours.iter().all(|b| b.end - b.start == HOUR));

        let end = T0 + 2 * DAY + HOUR;
        let (step, days) = series(&[], Some(T0), end, &TimeZone::UTC);
        assert_eq!(step, Step::Day);
        assert_eq!(days.len(), 3);
        assert_eq!((days[2].start, days[2].end), (T0 + 2 * DAY, end));
    }

    #[test]
    fn empty_hours_and_days_are_zeros() {
        let points = [point(T0 + 10 * 60_000), point(T0 + 3 * HOUR + 5 * 60_000)];
        let (_, hours) = series(&points, Some(T0), T0 + 5 * HOUR, &TimeZone::UTC);
        assert_eq!(runs(&hours), [1, 0, 0, 1, 0]);
        for gap in [1, 2, 4] {
            assert_eq!(hours[gap].totals, UsageTotals::default());
        }
        assert_eq!(hours[0].totals, points[0].totals);

        let points = [point(T0 + HOUR), point(T0 + 3 * DAY + 20 * HOUR)];
        let (step, days) = series(&points, Some(T0), T0 + 5 * DAY, &TimeZone::UTC);
        assert_eq!(step, Step::Day);
        assert_eq!(runs(&days), [1, 0, 0, 1, 0]);
        assert_eq!(days[1].totals, UsageTotals::default());
    }

    #[test]
    fn a_run_at_from_counts_and_one_at_the_end_does_not() {
        let points = [
            point(T0 - 1),
            point(T0),
            point(T0 + HOUR),
            point(T0 + 3 * HOUR),
        ];
        let (_, hours) = series(&points, Some(T0), T0 + 3 * HOUR, &TimeZone::UTC);
        assert_eq!(runs(&hours), [1, 1, 0]);
    }

    #[test]
    fn the_all_range_starts_at_the_earliest_runs_bucket() {
        let points = [point(T0 + 5 * DAY + HOUR), point(T0 + 3 * DAY + 5 * HOUR)];
        let (step, days) = series(&points, None, T0 + 6 * DAY, &TimeZone::UTC);
        assert_eq!(step, Step::Day);
        assert_eq!(days[0].start, T0 + 3 * DAY);
        assert_eq!(runs(&days), [1, 0, 1]);

        let (step, hours) = series(
            &[point(T0 + 5 * HOUR + 30 * 60_000)],
            None,
            T0 + 8 * HOUR,
            &TimeZone::UTC,
        );
        assert_eq!(step, Step::Hour);
        assert_eq!(hours[0].start, T0 + 5 * HOUR);
        assert_eq!(runs(&hours), [1, 0, 0]);

        assert_eq!(series(&[], None, T0, &TimeZone::UTC), (Step::Day, vec![]));
        assert!(series(&points, Some(T0), T0, &TimeZone::UTC).1.is_empty());
    }

    #[test]
    fn days_follow_local_midnight() {
        let plus_one = TimeZone::fixed(jiff::tz::offset(1));
        let (step, days) = series(&[], Some(T0), T0 + 3 * DAY, &plus_one);
        assert_eq!(step, Step::Day);
        let edges: Vec<(i64, i64)> = days.iter().map(|b| (b.start, b.end)).collect();
        assert_eq!(
            edges,
            [
                (T0, T0 + 23 * HOUR),
                (T0 + 23 * HOUR, T0 + 47 * HOUR),
                (T0 + 47 * HOUR, T0 + 71 * HOUR),
                (T0 + 71 * HOUR, T0 + 72 * HOUR),
            ]
        );
    }

    #[test]
    fn runs_without_a_task_count_in_the_series_and_add_up_sums_rows() {
        let rows = [
            row("starling", Some(1), 10, 0.5),
            row("lead", None, 20, 1.0),
        ];
        let t = add_up(&rows);
        assert_eq!((t.runs, t.tokens_in, t.cost_usd), (2, 30, 1.5));
        // A point carries no task: the lead's runs land in the series like any other.
        let (_, hours) = series(&[point(T0), point(T0)], Some(T0), T0 + HOUR, &TimeZone::UTC);
        assert_eq!(runs(&hours), [2]);
    }
}
