//! Enforcing the usage caps (record 0003). A project is over its cap when the share of a window that is used reaches the
//! cap that applies to it. That share is what the provider itself says of the owner's plan ([`seen`]), which counts all
//! they do with it, in Murmuria or outside. Until the provider says it, the share is what the runs of every project
//! would cost in the window (the last five hours, the last seven days) against that window's budget, a setting; with
//! no budget either, nothing is measured and only a cap of 0 % (no usage at all for that project) is enforced.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use serde::Serialize;

use crate::api::{AppState, Store};
use crate::caps::{self, UsageEvent};
use crate::claude::RateSignal;
use crate::db::{PlanWindow, Spend, Window};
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

    /// How long work it holds waits before it looks again, at `now`: until it resumes, within 5 s to a minute, so a
    /// raised cap is noticed within a minute.
    pub fn recheck_in(&self, now: i64) -> std::time::Duration {
        let ms = self
            .resumes_at
            .map_or(60_000, |at| (at - now).clamp(5_000, 60_000));
        std::time::Duration::from_millis(ms as u64)
    }
}

/// One window as the panel shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WindowUse {
    pub window: Window,
    pub budget_usd: f64,
    pub used_usd: f64,
    /// None while nobody said how much is used and the window has no budget.
    pub used_pct: Option<f64>,
    /// When the plan's window starts again, once its provider said it.
    pub resets_at: Option<i64>,
    pub cap_pct: f64,
    pub over: Option<Over>,
    /// What this project itself spent in the window.
    pub project_usd: f64,
    /// What the project's own runs were really charged in the window.
    pub project_paid_usd: f64,
}

/// The window a provider's name for it stands for; None for one the caps do not know.
pub(crate) fn window_of(name: &str) -> Option<Window> {
    match name {
        "five_hour" => Some(Window::FiveHour),
        "seven_day" => Some(Window::Weekly),
        _ => None,
    }
}

/// What the signals of a call say of the plan's windows: the last word on each one.
pub fn seen(provider: &str, signals: &[RateSignal], now: i64) -> Vec<PlanWindow> {
    let mut out: Vec<PlanWindow> = Vec::new();
    for s in signals {
        let (Some(window), Some(used_pct), Some(resets_at)) =
            (window_of(&s.window), s.utilization, s.resets_at)
        else {
            continue;
        };
        out.retain(|w| w.usage_window != window.as_str());
        out.push(PlanWindow {
            provider: provider.to_owned(),
            usage_window: window.as_str().to_owned(),
            used_pct,
            resets_at,
            seen_at: now,
        });
    }
    out
}

/// What the provider last said of a window, as it is now: once the window has started again nothing of it is used, until
/// a call says otherwise.
pub fn of_plan(all: &[PlanWindow], window: Window, now: i64) -> Option<PlanWindow> {
    let mut w = all
        .iter()
        .find(|w| w.provider == "claude" && w.usage_window == window.as_str())
        .cloned()?;
    if w.resets_at <= now {
        w.used_pct = 0.0;
    }
    Some(w)
}

/// When a window started again because a free reset was used: the newest `reset_used` event about that window (or
/// about every window) that has already happened.
pub fn reset_cut(events: &[UsageEvent], window: Window, now: i64) -> Option<i64> {
    events
        .iter()
        .filter(|e| e.name == crate::resets::Kind::ResetUsed.as_str() && e.at <= now)
        .filter(|e| {
            e.window.is_empty()
                || e.window == window.as_str()
                || window_of(&e.window) == Some(window)
        })
        .map(|e| e.at)
        .max()
}

/// What the provider said of a window, unless it said it before a reset that started the window again: that reading
/// no longer holds. A reading taken at the reset itself does.
pub fn after_reset(plan: Option<PlanWindow>, cut: Option<i64>) -> Option<PlanWindow> {
    plan.filter(|w| cut.is_none_or(|at| w.seen_at >= at))
}

/// Pure part: one window against its cap, by what the provider says of the plan, or else by the spending and a budget.
/// `since` is where a used reset started the window again: the spending before it is left out.
pub fn measure(
    window: Window,
    spends: &[Spend],
    budget: f64,
    plan: Option<&PlanWindow>,
    cap_pct: f64,
    since: Option<i64>,
    now: i64,
) -> WindowUse {
    let span = span_ms(window);
    let mut inside: Vec<&Spend> = spends
        .iter()
        .filter(|s| s.started_at > now - span && since.is_none_or(|at| s.started_at >= at))
        .collect();
    inside.sort_by_key(|s| s.started_at);
    let used = inside.iter().fold(0.0, |a, s| a + s.cost_usd);
    let used_pct = match plan {
        Some(w) => Some(w.used_pct),
        None => (budget > 0.0).then(|| used / budget * 100.0),
    };
    let starts_again = plan.map(|w| w.resets_at).filter(|at| *at > now);
    let over = if cap_pct <= 0.0 {
        Some(Over {
            window,
            used_pct: used_pct.unwrap_or(0.0),
            cap_pct,
            resumes_at: None,
        })
    } else if let Some(w) = plan {
        (w.used_pct >= cap_pct).then_some(Over {
            window,
            used_pct: w.used_pct,
            cap_pct,
            resumes_at: starts_again,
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
        resets_at: starts_again,
        cap_pct,
        over,
        project_usd: 0.0,
        project_paid_usd: 0.0,
    }
}

/// Both windows for a project, from the stored spending, caps and settings.
pub async fn report<S: Store>(
    st: &AppState<S>,
    project: i64,
    now: i64,
) -> Result<Vec<WindowUse>, sqlx::Error> {
    let events = st.store.usage_events().await?;
    report_with(st, project, now, &events).await
}

/// The same, with these usage events instead of the stored ones.
async fn report_with<S: Store>(
    st: &AppState<S>,
    project: i64,
    now: i64,
    events: &[UsageEvent],
) -> Result<Vec<WindowUse>, sqlx::Error> {
    let global = st.store.settings(None).await?;
    let own = st.store.settings(Some(project)).await?;
    measured(
        st,
        project,
        now,
        events,
        &settings::effective(&global, &own),
    )
    .await
}

/// The same, with the project's effective settings `all` already read.
async fn measured<S: Store>(
    st: &AppState<S>,
    project: i64,
    now: i64,
    events: &[UsageEvent],
    all: &[settings::Effective],
) -> Result<Vec<WindowUse>, sqlx::Error> {
    let plan = st.store.plan_windows().await?;
    let mut out = Vec::new();
    for window in [Window::FiveHour, Window::Weekly] {
        let rules = st.store.caps(window).await?;
        let cap = caps::effective(&rules, events, project, now);
        let budget = all
            .iter()
            .find(|e| e.key == budget_key(window))
            .and_then(|e| e.value.as_f64())
            .unwrap_or(0.0);
        let spends = st.store.spend_since(now - span_ms(window)).await?;
        let since = reset_cut(events, window, now);
        let plan = after_reset(of_plan(&plan, window, now), since);
        let mut used = measure(window, &spends, budget, plan.as_ref(), cap.pct, since, now);
        used.project_paid_usd = spends
            .iter()
            .filter(|s| s.project_id == project)
            .map(|s| s.paid_usd)
            .sum();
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
    longest(report(st, project, now).await.ok()?)
}

/// The same, as if these usage events were the stored ones.
pub async fn check_with<S: Store>(
    st: &AppState<S>,
    project: i64,
    now: i64,
    events: &[UsageEvent],
) -> Option<Over> {
    longest(report_with(st, project, now, events).await.ok()?)
}

/// [`check`], with the project's effective settings `all` already read.
pub async fn check_in<S: Store>(
    st: &AppState<S>,
    project: i64,
    now: i64,
    all: &[settings::Effective],
) -> Option<Over> {
    let events = st.store.usage_events().await.ok()?;
    longest(measured(st, project, now, &events, all).await.ok()?)
}

fn longest(report: Vec<WindowUse>) -> Option<Over> {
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

impl ProviderLimit {
    /// What a task the limit paused keeps as its reason: `limit|until|provider`.
    pub fn reason(&self) -> String {
        format!("limit|{}|{}", self.until, self.provider)
    }
}

/// Claude's five-hour limit, hit a minute before `now` and lasting an hour more; `known` when Claude dated it.
#[cfg(test)]
pub(crate) fn claude_limit(now: i64, known: bool) -> ProviderLimit {
    ProviderLimit {
        provider: "claude".into(),
        until: now + 3_600_000,
        known,
        text: "You've hit your 5-hour limit".into(),
        since: now - 60_000,
    }
}

/// Whether a task's pause reason is a limit of `provider`. A reason that names no provider counts for every one.
pub fn limit_of(reason: &str, provider: &str) -> bool {
    reason
        .strip_prefix("limit|")
        .is_some_and(|rest| rest.split_once('|').is_none_or(|(_, p)| p == provider))
}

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
        until: at.unwrap_or(now + GUESS_MS),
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

/// What the hold says when the plan charges extra usage ([`stop_extra`]): only a project whose owner allowed it goes on.
pub const EXTRA_NOT_ALLOWED: &str =
    "it began to charge extra usage, and you have not allowed extra usage for this project";

/// How far ahead a limit the provider gave no time for is guessed to end.
pub const GUESS_MS: i64 = 10 * 60_000;

/// Whether `l` is the hold on extra usage ([`stop_extra`]) with no time from the provider: a guess that never lets it
/// lapse ([`active`]).
pub fn guessed_hold(l: &ProviderLimit) -> bool {
    !l.known && l.text == EXTRA_NOT_ALLOWED
}

/// Hold Claude until its plan starts again: it began to charge extra usage. The monthly limit of real money alone
/// never lifts the hold; only a project whose owner armed extra usage goes on under it (`crate::outage::extra`). The
/// provider's time for it replaces a guess. True when it is news.
pub fn stop_extra(limits: &Limits, signals: &[RateSignal], now: i64) -> bool {
    let Some(extra) = signals.iter().rev().find(|s| s.overage) else {
        return false;
    };
    // The window that ran out is the one to wait for; both may have, so the later one.
    let until = signals
        .iter()
        .filter(|s| s.utilization.is_some_and(|u| u >= 100.0))
        .filter_map(|s| s.resets_at)
        .max()
        .or(extra.resets_at)
        .filter(|t| *t > now);
    let Ok(mut map) = limits.lock() else {
        return false;
    };
    if let Some(old) = map.get_mut("claude")
        && (old.until > now || guessed_hold(old))
    {
        if guessed_hold(old)
            && let Some(at) = until
        {
            old.until = at;
            old.known = true;
        }
        return false;
    }
    map.insert(
        "claude".into(),
        ProviderLimit {
            provider: "claude".into(),
            until: until.unwrap_or(now + GUESS_MS),
            known: until.is_some(),
            text: EXTRA_NOT_ALLOWED.into(),
            since: now,
        },
    );
    true
}

/// Whether what a call said shows the plan has usage again: no extra usage was charged and every window it read is
/// under 100 %. It says so only when it read at least one window.
pub fn plan_has_usage(signals: &[RateSignal]) -> bool {
    let mut read = signals
        .iter()
        .filter(|s| s.window != "overage")
        .filter_map(|s| s.utilization)
        .peekable();
    read.peek().is_some() && !signals.iter().any(|s| s.overage) && read.all(|u| u < 100.0)
}

/// The plan started again: what [`stop_extra`] held goes on. Nothing else lifts that hold before its time.
pub fn end_extra_hold(limits: &Limits) -> bool {
    let Ok(mut map) = limits.lock() else {
        return false;
    };
    let before = map.len();
    map.retain(|_, l| l.text != EXTRA_NOT_ALLOWED);
    map.len() != before
}

/// What passes after a limit's own time before anything counts on it being gone. The queue and what the limit cut short
/// share it, so the task that was cut is there to be claimed when the queue opens and no other one takes its place.
pub const LIFT_MARGIN: i64 = 15_000;

/// The provider's limit in force now, if any. A [`guessed_hold`] never lapses on its own: when its guess runs out it
/// is guessed again [`GUESS_MS`] ahead, and only a check call (`crate::resets::probe_due`) or the provider's word
/// lifts it.
pub fn active(limits: &Limits, provider: &str, now: i64) -> Option<ProviderLimit> {
    let mut map = limits.lock().ok()?;
    let l = map.get_mut(provider)?;
    if guessed_hold(l) && l.until + LIFT_MARGIN <= now {
        l.until = now + GUESS_MS;
    }
    Some(l.clone()).filter(|l| l.until + LIFT_MARGIN > now)
}

// ---- What the work cost ---------------------------------------------------------------------------------------

/// What a set of runs added up to. The cost is the one stored with each run: nothing asks the provider again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow)]
pub struct UsageTotals {
    pub runs: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tokens_cache: i64,
    /// What it would have cost paid by use: an estimate.
    pub cost_usd: f64,
    /// What was really charged.
    pub paid_usd: f64,
    pub duration_ms: i64,
}

impl UsageTotals {
    fn add(&mut self, o: &UsageTotals) {
        self.runs += o.runs;
        self.tokens_in += o.tokens_in;
        self.tokens_out += o.tokens_out;
        self.tokens_cache += o.tokens_cache;
        self.cost_usd += o.cost_usd;
        self.paid_usd += o.paid_usd;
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

/// The runs of one department (the key of their task's department, empty for none), one model and one request
/// (None for none), already summed. The request is the run's own, else its task's.
#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct UsageCell {
    pub department: String,
    pub provider: String,
    pub model: String,
    pub request_id: Option<i64>,
    pub request_number: Option<i64>,
    pub request_title: Option<String>,
    #[sqlx(flatten)]
    pub totals: UsageTotals,
}

/// The seat runs of one order summed by the model the order's seat was given first and the model the runs used.
#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct ChosenRow {
    pub department: String,
    pub task_id: i64,
    pub chosen_model: String,
    pub chosen_effort: String,
    pub provider: String,
    pub model: String,
    /// How many of the runs were moved up to a stronger model after a failed round.
    pub escalated: i64,
    /// How many of the runs were moved off a restricted model.
    pub rerouted: i64,
    #[sqlx(flatten)]
    pub totals: UsageTotals,
}

/// What the other queries gave besides the rows by role and task: the runs one by one for the series, the grouped
/// cells, the chosen rows and the titles of the project's tasks.
#[derive(Debug, Clone, Copy)]
pub struct Grouped<'a> {
    pub points: &'a [UsagePoint],
    pub cells: &'a [UsageCell],
    pub chosen: &'a [ChosenRow],
    pub titles: &'a HashMap<i64, String>,
}

impl<'a> Grouped<'a> {
    /// Nothing besides the titles.
    pub fn titles(titles: &'a HashMap<i64, String>) -> Self {
        Self {
            points: &[],
            cells: &[],
            chosen: &[],
            titles,
        }
    }
}

/// The runs of one department; the key is empty for the lead's and the project's calls.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DepartmentUsage {
    pub department: String,
    #[serde(flatten)]
    pub totals: UsageTotals,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelUsage {
    pub provider: String,
    pub model: String,
    #[serde(flatten)]
    pub totals: UsageTotals,
}

/// The runs that worked for one request: its direction's own and those of its pieces and orders.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RequestUsage {
    pub request_id: i64,
    pub number: i64,
    pub title: String,
    #[serde(flatten)]
    pub totals: UsageTotals,
}

/// A model the runs of a choice really used.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsedModel {
    pub provider: String,
    pub model: String,
    pub runs: i64,
    pub cost_usd: f64,
}

/// What the head chose for one order (its model per seat and its effort) against what its seats' runs used.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChosenTask {
    pub task_id: i64,
    pub title: String,
    pub effort: String,
    /// The models the head gave its seats, each once.
    pub chosen: Vec<String>,
    pub used: Vec<UsedModel>,
    pub runs: i64,
    pub cost_usd: f64,
    pub escalated: i64,
    pub rerouted: i64,
}

/// The same for every order of one department.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChosenDepartment {
    pub department: String,
    pub chosen: Vec<String>,
    pub used: Vec<UsedModel>,
    pub runs: i64,
    pub cost_usd: f64,
    pub escalated: i64,
    pub rerouted: i64,
    pub tasks: Vec<ChosenTask>,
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
    /// The runs of each request, the costliest first. A run counts for its own request, else for its task's; the
    /// runs of no request are in `outside_request`, not here.
    pub by_request: Vec<RequestUsage>,
    /// The runs that worked for no request (the lead's chat, or work filed by hand).
    pub outside_request: UsageTotals,
    /// By the department of the run's task; the lead's and the project's calls are under the empty key.
    pub by_department: Vec<DepartmentUsage>,
    pub by_model: Vec<ModelUsage>,
    /// What each department's heads chose against what the runs used.
    pub chosen: Vec<ChosenDepartment>,
    /// Whether `series` goes by the hour or by the day.
    pub step: Step,
    /// The range in local hours or days, oldest first, with zeros where nothing ran.
    pub series: Vec<UsageBucket>,
    /// The totals of the period of the same length right before `from`; None without `from`. Filled by the API
    /// handler.
    pub previous: Option<UsageTotals>,
}

fn add_used(used: &mut Vec<UsedModel>, provider: &str, model: &str, runs: i64, cost_usd: f64) {
    match used
        .iter_mut()
        .find(|u| u.provider == provider && u.model == model)
    {
        Some(u) => {
            u.runs += runs;
            u.cost_usd += cost_usd;
        }
        None => used.push(UsedModel {
            provider: provider.to_owned(),
            model: model.to_owned(),
            runs,
            cost_usd,
        }),
    }
}

fn sort_used(used: &mut [UsedModel]) {
    used.sort_by(|a, b| {
        b.cost_usd
            .total_cmp(&a.cost_usd)
            .then_with(|| (&a.provider, &a.model).cmp(&(&b.provider, &b.model)))
    });
}

/// Puts the chosen rows by department and by task: the models the head gave its seats against the ones the runs
/// used, with how many runs were escalated or rerouted. The costliest first, ties by key or id.
fn chosen_departments(rows: &[ChosenRow], titles: &HashMap<i64, String>) -> Vec<ChosenDepartment> {
    let mut by_task: HashMap<i64, ChosenTask> = HashMap::new();
    let mut task_department: HashMap<i64, &str> = HashMap::new();
    for r in rows {
        task_department.insert(r.task_id, &r.department);
        let t = by_task.entry(r.task_id).or_insert_with(|| ChosenTask {
            task_id: r.task_id,
            title: titles.get(&r.task_id).cloned().unwrap_or_default(),
            effort: r.chosen_effort.clone(),
            chosen: Vec::new(),
            used: Vec::new(),
            runs: 0,
            cost_usd: 0.0,
            escalated: 0,
            rerouted: 0,
        });
        if !r.chosen_model.is_empty() && !t.chosen.contains(&r.chosen_model) {
            t.chosen.push(r.chosen_model.clone());
        }
        add_used(
            &mut t.used,
            &r.provider,
            &r.model,
            r.totals.runs,
            r.totals.cost_usd,
        );
        t.runs += r.totals.runs;
        t.cost_usd += r.totals.cost_usd;
        t.escalated += r.escalated;
        t.rerouted += r.rerouted;
    }
    let mut departments: HashMap<&str, ChosenDepartment> = HashMap::new();
    for (id, mut t) in by_task {
        t.chosen.sort();
        sort_used(&mut t.used);
        let key = task_department.get(&id).copied().unwrap_or_default();
        let d = departments.entry(key).or_insert_with(|| ChosenDepartment {
            department: key.to_owned(),
            chosen: Vec::new(),
            used: Vec::new(),
            runs: 0,
            cost_usd: 0.0,
            escalated: 0,
            rerouted: 0,
            tasks: Vec::new(),
        });
        for m in &t.chosen {
            if !d.chosen.contains(m) {
                d.chosen.push(m.clone());
            }
        }
        for u in &t.used {
            add_used(&mut d.used, &u.provider, &u.model, u.runs, u.cost_usd);
        }
        d.runs += t.runs;
        d.cost_usd += t.cost_usd;
        d.escalated += t.escalated;
        d.rerouted += t.rerouted;
        d.tasks.push(t);
    }
    let mut out: Vec<ChosenDepartment> = departments.into_values().collect();
    for d in &mut out {
        d.chosen.sort();
        sort_used(&mut d.used);
        d.tasks.sort_by(|a, b| {
            b.cost_usd
                .total_cmp(&a.cost_usd)
                .then_with(|| a.task_id.cmp(&b.task_id))
        });
    }
    out.sort_by(|a, b| {
        b.cost_usd
            .total_cmp(&a.cost_usd)
            .then_with(|| a.department.cmp(&b.department))
    });
    out
}

/// Pure part: spreads the summed rows into totals, by role and by task, the costliest first (ties by role or id).
/// Runs without a task count in the totals and by role, never by task, so the roles always add up to the totals.
/// The runs one by one (`grouped.points`) make the series up to `to`, or up to `now` when `to` is open. The grouped
/// cells spread the same runs by request, department and model, and the chosen rows put what each order's head
/// chose against what its starlings used.
pub fn summarize(
    rows: &[UsageRow],
    grouped: Grouped,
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
            title: grouped.titles.get(&task_id).cloned().unwrap_or_default(),
            totals,
        })
        .collect();
    by_task.sort_by(|a, b| {
        b.totals
            .cost_usd
            .total_cmp(&a.totals.cost_usd)
            .then_with(|| a.task_id.cmp(&b.task_id))
    });
    let mut departments: HashMap<&str, UsageTotals> = HashMap::new();
    let mut models: HashMap<(&str, &str), UsageTotals> = HashMap::new();
    let mut requests: HashMap<i64, (i64, String, UsageTotals)> = HashMap::new();
    let mut outside_request = UsageTotals::default();
    for c in grouped.cells {
        departments.entry(&c.department).or_default().add(&c.totals);
        models
            .entry((&c.provider, &c.model))
            .or_default()
            .add(&c.totals);
        match c.request_id {
            Some(id) => requests
                .entry(id)
                .or_insert_with(|| {
                    (
                        c.request_number.unwrap_or_default(),
                        c.request_title.clone().unwrap_or_default(),
                        UsageTotals::default(),
                    )
                })
                .2
                .add(&c.totals),
            None => outside_request.add(&c.totals),
        }
    }
    let mut by_department: Vec<DepartmentUsage> = departments
        .into_iter()
        .map(|(department, totals)| DepartmentUsage {
            department: department.to_owned(),
            totals,
        })
        .collect();
    by_department.sort_by(|a, b| {
        b.totals
            .cost_usd
            .total_cmp(&a.totals.cost_usd)
            .then_with(|| a.department.cmp(&b.department))
    });
    let mut by_model: Vec<ModelUsage> = models
        .into_iter()
        .map(|((provider, model), totals)| ModelUsage {
            provider: provider.to_owned(),
            model: model.to_owned(),
            totals,
        })
        .collect();
    by_model.sort_by(|a, b| {
        b.totals
            .cost_usd
            .total_cmp(&a.totals.cost_usd)
            .then_with(|| (&a.provider, &a.model).cmp(&(&b.provider, &b.model)))
    });
    let mut by_request: Vec<RequestUsage> = requests
        .into_iter()
        .map(|(request_id, (number, title, totals))| RequestUsage {
            request_id,
            number,
            title,
            totals,
        })
        .collect();
    by_request.sort_by(|a, b| {
        b.totals
            .cost_usd
            .total_cmp(&a.totals.cost_usd)
            .then_with(|| a.request_id.cmp(&b.request_id))
    });
    let chosen = chosen_departments(grouped.chosen, grouped.titles);
    let (step, series) = series(grouped.points, from, to.unwrap_or(now), tz);
    UsageSummary {
        from,
        to,
        totals,
        by_role,
        by_task,
        by_request,
        outside_request,
        by_department,
        by_model,
        chosen,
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
                paid_usd: 0.0,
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
        let s = summarize(
            &rows,
            Grouped::titles(&titles),
            Some(5),
            None,
            0,
            &TimeZone::UTC,
        );
        assert_eq!((s.from, s.to), (Some(5), None));
        assert_eq!(
            s.totals,
            UsageTotals {
                runs: 4,
                tokens_in: 100,
                tokens_out: 200,
                tokens_cache: 4,
                cost_usd: 3.75,
                paid_usd: 0.0,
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
        let none = HashMap::new();
        let s = summarize(&rows, Grouped::titles(&none), None, None, 0, &TimeZone::UTC);
        let roles: Vec<&str> = s.by_role.iter().map(|r| r.role.as_str()).collect();
        assert_eq!(roles, ["head", "tester"]);
        let ids: Vec<i64> = s.by_task.iter().map(|t| t.task_id).collect();
        assert_eq!(ids, [3, 9]);
        assert_eq!(s.by_task[0].title, "", "a task without a title");

        let empty = summarize(&[], Grouped::titles(&none), None, None, 0, &TimeZone::UTC);
        assert_eq!(empty.totals, UsageTotals::default());
        assert!(empty.by_role.is_empty() && empty.by_task.is_empty());
    }

    fn cell(department: &str, model: &str, request: Option<i64>, cost: f64) -> UsageCell {
        UsageCell {
            department: department.into(),
            provider: "claude".into(),
            model: model.into(),
            request_id: request,
            request_number: request.map(|r| r + 10),
            request_title: request.map(|r| format!("Request {r}")),
            totals: UsageTotals {
                runs: 1,
                tokens_in: 10,
                tokens_out: 20,
                tokens_cache: 1,
                cost_usd: cost,
                paid_usd: 0.0,
                duration_ms: 100,
            },
        }
    }

    fn sum_of<'a>(parts: impl Iterator<Item = &'a UsageTotals>) -> UsageTotals {
        let mut sum = UsageTotals::default();
        parts.for_each(|t| sum.add(t));
        sum
    }

    #[test]
    fn departments_and_models_add_up_and_requests_leave_the_rest_out() {
        // The rows by role and the cells are the same four runs.
        let rows = [
            row("starling", Some(1), 10, 1.0),
            row("head", Some(1), 10, 0.5),
            row("starling", Some(2), 10, 2.0),
            row("lead", None, 10, 0.25),
        ];
        let cells = [
            cell("design", "sonnet", Some(1), 1.0),
            // The direction's own run: it has a request and no task.
            cell("", "opus", Some(1), 0.5),
            cell("code", "sonnet", None, 2.0),
            cell("", "opus", None, 0.25),
        ];
        let none = HashMap::new();
        let grouped = Grouped {
            cells: &cells,
            ..Grouped::titles(&none)
        };
        let s = summarize(&rows, grouped, None, None, 0, &TimeZone::UTC);
        assert_eq!(sum_of(s.by_department.iter().map(|d| &d.totals)), s.totals);
        assert_eq!(sum_of(s.by_model.iter().map(|m| &m.totals)), s.totals);
        let departments: Vec<(&str, f64)> = s
            .by_department
            .iter()
            .map(|d| (d.department.as_str(), d.totals.cost_usd))
            .collect();
        assert_eq!(
            departments,
            [("code", 2.0), ("design", 1.0), ("", 0.75)],
            "the costliest first; the lead's calls under no department"
        );
        let models: Vec<(&str, i64)> = s
            .by_model
            .iter()
            .map(|m| (m.model.as_str(), m.totals.runs))
            .collect();
        assert_eq!(models, [("sonnet", 2), ("opus", 2)]);
        // The direction's run counts for the request; the runs of no request are the note, not a row.
        assert_eq!(s.by_request.len(), 1);
        assert_eq!(
            (s.by_request[0].number, s.by_request[0].totals.runs),
            (11, 2)
        );
        assert_eq!(s.by_request[0].title, "Request 1");
        assert_eq!(s.outside_request.runs, 2);
        let mut all = s.outside_request.clone();
        all.add(&s.by_request[0].totals);
        assert_eq!(all, s.totals, "the requests and the rest are every run");
    }

    fn chosen(
        department: &str,
        task: i64,
        picked: &str,
        used: &str,
        runs: i64,
        escalated: i64,
        rerouted: i64,
    ) -> ChosenRow {
        let mut c = cell(department, used, None, 0.5 * runs as f64).totals;
        c.runs = runs;
        ChosenRow {
            department: department.into(),
            task_id: task,
            chosen_model: picked.into(),
            chosen_effort: "high".into(),
            provider: "claude".into(),
            model: used.into(),
            escalated,
            rerouted,
            totals: c,
        }
    }

    #[test]
    fn chosen_against_launched_counts_what_was_moved() {
        let rows = [
            chosen("code", 1, "sonnet", "sonnet", 2, 0, 0),
            chosen("code", 1, "sonnet", "opus", 1, 1, 0),
            chosen("code", 2, "haiku", "sonnet", 1, 0, 1),
            chosen("design", 3, "opus", "opus", 1, 0, 0),
        ];
        let titles = HashMap::from([(1, "Api".to_owned())]);
        let grouped = Grouped {
            chosen: &rows,
            ..Grouped::titles(&titles)
        };
        let s = summarize(&[], grouped, None, None, 0, &TimeZone::UTC);
        let names: Vec<&str> = s.chosen.iter().map(|d| d.department.as_str()).collect();
        assert_eq!(names, ["code", "design"], "the costliest department first");
        let code = &s.chosen[0];
        assert_eq!(
            (code.runs, code.escalated, code.rerouted),
            (4, 1, 1),
            "every task of the department counts"
        );
        assert_eq!(code.chosen, ["haiku", "sonnet"]);
        let used: Vec<(&str, i64)> = code
            .used
            .iter()
            .map(|u| (u.model.as_str(), u.runs))
            .collect();
        assert_eq!(used, [("sonnet", 3), ("opus", 1)]);
        let api = code.tasks.iter().find(|t| t.task_id == 1).unwrap();
        assert_eq!(api.title, "Api");
        assert_eq!(
            (api.chosen.as_slice(), api.runs, api.escalated, api.rerouted),
            (&["sonnet".to_owned()][..], 3, 1, 0)
        );
        assert_eq!(api.effort, "high");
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
        assert_eq!(guess.until, NOW + GUESS_MS);
    }

    const NOW: i64 = 1_798_000_000_000;

    fn spend(ago_h: i64, cost: f64) -> Spend {
        Spend {
            project_id: 1,
            started_at: NOW - ago_h * HOUR,
            cost_usd: cost,
            paid_usd: 0.0,
        }
    }

    #[test]
    fn under_the_cap_nothing_stops() {
        let w = measure(
            Window::FiveHour,
            &[spend(1, 2.0)],
            10.0,
            None,
            50.0,
            None,
            NOW,
        );
        assert_eq!(w.used_pct, Some(20.0));
        assert!(w.over.is_none());
    }

    fn signal(window: &str, used: f64, resets_at: i64) -> RateSignal {
        RateSignal {
            window: window.into(),
            status: "allowed".into(),
            resets_at: Some(resets_at),
            utilization: Some(used),
            overage: false,
        }
    }

    #[test]
    fn the_last_word_of_the_provider_on_each_window_is_kept() {
        let said = [
            signal("five_hour", 20.0, NOW + HOUR),
            signal("seven_day", 79.0, NOW + 9 * HOUR),
            signal("seven_day_opus", 90.0, NOW + 9 * HOUR),
            signal("seven_day", 81.0, NOW + 9 * HOUR),
        ];
        let kept = seen("claude", &said, NOW);
        let kept: Vec<_> = kept
            .iter()
            .map(|w| (w.usage_window.as_str(), w.used_pct))
            .collect();
        assert_eq!(kept, [("five_hour", 20.0), ("weekly", 81.0)]);
    }

    #[test]
    fn extra_usage_the_owner_did_not_allow_holds_claude_until_the_plan_starts_again() {
        let limits = Limits::default();
        let mut week = signal("seven_day", 100.0, NOW + 9 * HOUR);
        let said = |w: &RateSignal| [signal("five_hour", 20.0, NOW + HOUR), w.clone()];
        assert!(!stop_extra(&limits, &said(&week), NOW), "nothing extra yet");
        week.overage = true;
        assert!(stop_extra(&limits, &said(&week), NOW));
        assert!(!stop_extra(&limits, &said(&week), NOW), "said once");
        assert_eq!(
            active(&limits, "claude", NOW).map(|l| (l.until, l.known)),
            Some((NOW + 9 * HOUR, true))
        );
        assert!(end_extra_hold(&limits));
        assert!(active(&limits, "claude", NOW).is_none());
        // The plan starting again lifts nothing else.
        hit(&limits, "claude", "rate limit", NOW);
        assert!(!end_extra_hold(&limits));
        assert!(active(&limits, "claude", NOW).is_some());
    }

    #[test]
    fn a_hold_on_extra_usage_with_no_time_never_lapses_and_takes_the_providers_time_when_it_comes()
    {
        let limits = Limits::default();
        let mut undated = signal("seven_day", 100.0, NOW);
        (undated.resets_at, undated.overage) = (None, true);
        assert!(stop_extra(&limits, &[undated.clone()], NOW));
        let first = active(&limits, "claude", NOW).unwrap();
        assert!(guessed_hold(&first) && first.until == NOW + GUESS_MS);
        // Long past its guess the hold is still there, guessed again from then; nothing else changes.
        let later = NOW + 3 * HOUR;
        let again = active(&limits, "claude", later).expect("a money hold does not lapse");
        assert_eq!(
            (again.until, again.since, again.known),
            (later + GUESS_MS, NOW, false)
        );
        assert!(!stop_extra(&limits, &[undated], later), "no news");
        // The provider's time replaces the guess, and that hold lifts on it.
        let dated = RateSignal {
            overage: true,
            ..signal("seven_day", 100.0, later + HOUR)
        };
        assert!(!stop_extra(&limits, &[dated], later));
        let held = active(&limits, "claude", later).unwrap();
        assert_eq!(
            (held.until, held.known, held.since),
            (later + HOUR, true, NOW)
        );
        assert!(active(&limits, "claude", later + HOUR + LIFT_MARGIN).is_none());
        // A limit that is no hold on extra usage lapses on its guess.
        let (guess, _) = hit(&limits, "other", "rate limit", NOW);
        assert!(!guessed_hold(&guess));
        assert!(active(&limits, "other", guess.until + LIFT_MARGIN).is_none());
    }

    #[test]
    fn the_plan_has_usage_again_only_when_every_window_read_is_under_its_limit_and_nothing_extra_was_charged()
     {
        let five = signal("five_hour", 20.0, NOW + HOUR);
        let mut week = signal("seven_day", 99.0, NOW + 9 * HOUR);
        assert!(plan_has_usage(&[five.clone(), week.clone()]));
        assert!(!plan_has_usage(&[]), "nothing read says nothing");
        let unread = RateSignal {
            utilization: None,
            ..five.clone()
        };
        assert!(!plan_has_usage(&[unread]));
        week.utilization = Some(100.0);
        assert!(!plan_has_usage(&[five.clone(), week.clone()]));
        week.utilization = Some(40.0);
        week.overage = true;
        assert!(!plan_has_usage(&[five, week]), "a call charged extra usage");
    }

    #[test]
    fn a_cap_is_measured_against_what_the_provider_says_of_the_plan() {
        let plan = seen("claude", &[signal("seven_day", 81.0, NOW + 9 * HOUR)], NOW);
        let at = |now| of_plan(&plan, Window::Weekly, now).unwrap();
        // Neither the budget nor what the runs cost matters once the provider spoke.
        let w = |cap| {
            measure(
                Window::Weekly,
                &[spend(1, 1.0)],
                0.0,
                Some(&at(NOW)),
                cap,
                None,
                NOW,
            )
        };
        let over = w(80.0).over.expect("over 80 %");
        assert_eq!(
            (over.used_pct, over.resumes_at),
            (81.0, Some(NOW + 9 * HOUR))
        );
        assert!(w(100.0).over.is_none());
        assert_eq!(w(100.0).used_pct, Some(81.0));
        // A window that started again has used nothing yet.
        let later = NOW + 10 * HOUR;
        let again = measure(
            Window::Weekly,
            &[],
            0.0,
            Some(&at(later)),
            80.0,
            None,
            later,
        );
        assert_eq!((again.used_pct, again.resets_at), (Some(0.0), None));
        assert!(again.over.is_none());
        assert!(of_plan(&plan, Window::FiveHour, NOW).is_none());
    }

    #[test]
    fn reaching_the_cap_stops_and_names_when_old_usage_leaves() {
        // 10 $ budget, cap 50 %: 3 $ four hours ago and 3 $ one hour ago make 60 %.
        let spends = [spend(4, 3.0), spend(1, 3.0)];
        let w = measure(Window::FiveHour, &spends, 10.0, None, 50.0, None, NOW);
        let over = w.over.expect("over the cap");
        assert_eq!(over.used_pct, 60.0);
        // The older run leaves the five-hour window one hour from now; 30 % is under the cap.
        assert_eq!(over.resumes_at, Some(NOW + HOUR));
        // Right at the cap counts as reached.
        let exact = measure(
            Window::FiveHour,
            &[spend(1, 5.0)],
            10.0,
            None,
            50.0,
            None,
            NOW,
        );
        assert!(exact.over.is_some());
    }

    #[test]
    fn usage_older_than_the_window_does_not_count() {
        let w = measure(
            Window::FiveHour,
            &[spend(6, 9.0)],
            10.0,
            None,
            50.0,
            None,
            NOW,
        );
        assert_eq!(w.used_usd, 0.0);
        assert!(w.over.is_none());
        let week = measure(
            Window::Weekly,
            &[spend(6, 9.0)],
            10.0,
            None,
            50.0,
            None,
            NOW,
        );
        assert!(week.over.is_some());
    }

    fn event(name: &str, window: &str, hours_ago: i64) -> UsageEvent {
        UsageEvent {
            name: name.into(),
            at: NOW - hours_ago * HOUR,
            provider: "claude".into(),
            window: window.into(),
            source: "detected".into(),
            evidence: String::new(),
        }
    }

    #[test]
    fn a_used_reset_leaves_out_the_spending_before_it() {
        // 4 $ three hours ago, 2 $ half an hour ago; the reset was an hour ago.
        let spends = [spend(3, 4.0), spend(0, 2.0)];
        let reset = [event("reset_used", "", 1)];
        for window in [Window::FiveHour, Window::Weekly] {
            let before = measure(window, &spends, 10.0, None, 50.0, None, NOW);
            assert_eq!(before.used_usd, 6.0);
            let since = reset_cut(&reset, window, NOW);
            assert_eq!(since, Some(NOW - HOUR));
            let after = measure(window, &spends, 10.0, None, 50.0, since, NOW);
            assert_eq!((after.used_usd, after.used_pct), (2.0, Some(20.0)));
            assert!(before.over.is_some() && after.over.is_none());
        }
    }

    #[test]
    fn the_retry_after_a_reset_counts_only_what_came_after_it() {
        // Cap 10 % of 10 $: the 2 $ after the reset are over it, and they leave the window five hours after they began.
        let spends = [spend(3, 4.0), spend(0, 2.0)];
        let w = measure(
            Window::FiveHour,
            &spends,
            10.0,
            None,
            10.0,
            Some(NOW - HOUR),
            NOW,
        );
        assert_eq!(w.over.and_then(|o| o.resumes_at), Some(NOW + 5 * HOUR));
    }

    #[test]
    fn a_reset_for_one_window_leaves_the_other_as_it_was() {
        let spends = [spend(3, 4.0)];
        let reset = [event("reset_used", "five_hour", 1)];
        let five = reset_cut(&reset, Window::FiveHour, NOW);
        let week = reset_cut(&reset, Window::Weekly, NOW);
        assert_eq!(week, None);
        assert_eq!(
            measure(Window::FiveHour, &spends, 10.0, None, 50.0, five, NOW).used_usd,
            0.0
        );
        assert_eq!(
            measure(Window::Weekly, &spends, 10.0, None, 50.0, week, NOW).used_usd,
            4.0
        );
    }

    #[test]
    fn only_a_used_reset_that_has_happened_moves_the_start() {
        let events = [
            event("usage_promotion", "", 1),
            event("reset_used", "", 3),
            event("reset_used", "", -2),
        ];
        assert_eq!(
            reset_cut(&events, Window::Weekly, NOW),
            Some(NOW - 3 * HOUR)
        );
        assert_eq!(reset_cut(&events[..1], Window::Weekly, NOW), None);
    }

    #[test]
    fn a_reading_from_before_a_reset_is_dropped_and_a_later_one_kept() {
        let plan = |seen_at| PlanWindow {
            provider: "claude".into(),
            usage_window: "weekly".into(),
            used_pct: 90.0,
            resets_at: NOW + HOUR,
            seen_at,
        };
        let cut = Some(NOW - HOUR);
        assert!(after_reset(Some(plan(NOW - 2 * HOUR)), cut).is_none());
        assert!(after_reset(Some(plan(NOW)), cut).is_some());
        assert!(after_reset(Some(plan(NOW - 2 * HOUR)), None).is_some());
        assert!(after_reset(Some(plan(NOW - HOUR)), cut).is_some());
    }

    #[test]
    fn a_detected_weekly_reset_cuts_the_weekly_window() {
        let events = [event("reset_used", "seven_day", 2)];
        assert_eq!(
            reset_cut(&events, Window::Weekly, NOW),
            Some(NOW - 2 * HOUR)
        );
        assert_eq!(reset_cut(&events, Window::FiveHour, NOW), None);
    }

    #[test]
    fn a_limit_reason_names_its_provider() {
        let limit = ProviderLimit {
            provider: "claude".into(),
            until: 42,
            known: true,
            text: String::new(),
            since: 0,
        };
        assert_eq!(limit.reason(), "limit|42|claude");
        assert!(limit_of(&limit.reason(), "claude"));
        assert!(!limit_of(&limit.reason(), "openai"));
        assert!(limit_of("limit|42", "openai"));
        assert!(!limit_of("cap|weekly|60|50|", "claude"));
        assert!(!limit_of("model|ollama:x|down", "ollama"));
    }

    #[test]
    fn without_a_budget_only_a_zero_cap_stops() {
        let spends = [spend(1, 100.0)];
        let w = measure(Window::Weekly, &spends, 0.0, None, 10.0, None, NOW);
        assert_eq!((w.used_pct, w.over), (None, None));
        let zero = measure(Window::Weekly, &spends, 0.0, None, 0.0, None, NOW);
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
                paid_usd: 0.0,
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
