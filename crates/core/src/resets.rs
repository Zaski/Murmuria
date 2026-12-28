//! Telling an early usage-window reset or a usage promotion from a normal rollover, and acting on it. The rules
//! ([`Readings::observe`], [`lifted_early`]) are pure: readings in, the detected event out. [`observe`] feeds them
//! every Claude-backed call and, on a detection, records the event, lifts the provider's limit, releases the tasks
//! it held and tells the owner once.

use std::collections::{BTreeMap, HashMap};

use serde_json::json;

use crate::api::{AppState, Store};
use crate::caps::{NewEvent, UsageEvent};
use crate::claude::RateSignal;
use crate::usage::{ProviderLimit, window_of};

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;

/// A window whose reset time is this close to (or before) the reading ended on time.
const ROLLOVER_GRACE_MS: i64 = 2 * MINUTE_MS;
/// A new reset time that moves by more than this is a different window, not jitter.
const RESET_SHIFT_MS: i64 = 30 * MINUTE_MS;
/// The least a utilization has to fall, in percentage points, to count.
const UTILIZATION_DROP: f64 = 25.0;
/// A utilization at or below this after a drop means the window was emptied.
const EMPTIED_UTILIZATION: f64 = 10.0;
/// A limit lifted by more than this ahead of its end time was lifted early.
const LIFT_MARGIN_MS: i64 = 5 * MINUTE_MS;

const FIVE_HOUR_SPAN_MS: i64 = 5 * HOUR_MS;
const SEVEN_DAY_SPAN_MS: i64 = 7 * DAY_MS;

/// What a provider said about one window at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Observation {
    pub provider: String,
    pub window: String,
    /// When the window resets, in ms.
    pub resets_at: Option<i64>,
    /// How much of the window is used, in percent.
    pub utilization: Option<f64>,
    pub status: String,
    /// When the reading was taken, in ms.
    pub at: i64,
}

impl Observation {
    pub fn from_signal(provider: &str, signal: &RateSignal, now: i64) -> Self {
        Self {
            provider: provider.to_owned(),
            window: signal.window.clone(),
            resets_at: signal.resets_at,
            utilization: signal.utilization,
            status: signal.status.clone(),
            at: now,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    ResetUsed,
    Promotion,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::ResetUsed => "reset_used",
            Kind::Promotion => "usage_promotion",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Detected {
    pub kind: Kind,
    pub provider: String,
    pub window: String,
    /// When the reset happened, in ms.
    pub at: i64,
    /// Old against new values, in short English.
    pub evidence: String,
}

/// The last reading of every provider and window.
#[derive(Debug, Default)]
pub struct Readings {
    last: HashMap<(String, String), Observation>,
}

impl Readings {
    /// Compare a reading with the previous one of the same provider and window, and keep it as the new baseline.
    pub fn observe(&mut self, obs: Observation) -> Option<Detected> {
        let key = (obs.provider.clone(), obs.window.clone());
        let prev = self.last.insert(key, obs.clone())?;
        detect(&prev, &obs)
    }
}

fn detect(prev: &Observation, obs: &Observation) -> Option<Detected> {
    // Without a previous reset time there is no telling whether the old window still had time left.
    let prev_end = prev.resets_at?;
    if prev_end <= obs.at + ROLLOVER_GRACE_MS {
        return None;
    }
    let found = |kind, at| Detected {
        kind,
        provider: obs.provider.clone(),
        window: obs.window.clone(),
        at,
        evidence: evidence(prev, obs),
    };
    if let Some(new_end) = obs.resets_at
        && (new_end - prev_end).abs() > RESET_SHIFT_MS
    {
        let started = span_ms(&obs.window).map_or(obs.at, |span| prev.at.max(new_end - span));
        return Some(found(Kind::ResetUsed, started));
    }
    let (old, new) = (prev.utilization?, obs.utilization?);
    if old - new < UTILIZATION_DROP {
        return None;
    }
    let kind = if new <= EMPTIED_UTILIZATION {
        Kind::ResetUsed
    } else {
        Kind::Promotion
    };
    Some(found(kind, obs.at))
}

/// How long a window lasts, when the name says it.
fn span_ms(window: &str) -> Option<i64> {
    if window == "five_hour" {
        Some(FIVE_HOUR_SPAN_MS)
    } else if window.starts_with("seven_day") {
        Some(SEVEN_DAY_SPAN_MS)
    } else {
        None
    }
}

fn evidence(prev: &Observation, obs: &Observation) -> String {
    let time = |t: Option<i64>| t.map_or_else(|| "unknown".to_owned(), |t| t.to_string());
    let percent = |u: Option<f64>| u.map_or_else(|| "unknown".to_owned(), |u| format!("{u:.1}%"));
    format!(
        "resets_at {} -> {}, utilization {} -> {}",
        time(prev.resets_at),
        time(obs.resets_at),
        percent(prev.utilization),
        percent(obs.utilization),
    )
}

/// A limit the provider dated itself that is overtaken by a successful call well before its end: the limit was lifted
/// early. A guessed limit never counts, and neither does a call that `started` before the limit was hit (it was
/// already running, so its success says nothing of the limit). Nor does the hold on extra usage: the provider answers
/// under it, charging extra usage, so a success there is a call the owner paid for, not a lift.
pub fn lifted_early(limit: &ProviderLimit, started: i64, success_at: i64) -> Option<Detected> {
    if !limit.known
        || limit.text == crate::usage::EXTRA_NOT_ALLOWED
        || started <= limit.since
        || success_at >= limit.until - LIFT_MARGIN_MS
    {
        return None;
    }
    Some(Detected {
        kind: Kind::ResetUsed,
        provider: limit.provider.clone(),
        window: limit_window(&limit.text).to_owned(),
        at: success_at,
        evidence: format!(
            "call succeeded at {success_at} while the limit ran until {}",
            limit.until
        ),
    })
}

/// The window a limit text names, or `limit` when it names none.
fn limit_window(text: &str) -> &'static str {
    let text = text.to_lowercase();
    if text.contains("5-hour") {
        "five_hour"
    } else if text.contains("weekly") {
        "seven_day"
    } else {
        "limit"
    }
}

/// Whether a used reset of `window` ends the provider's `limit`: always when no limit is in force (tasks a past limit
/// paused still wait) or when its text names no window, else only for the limit's own window. A weekly reset leaves a
/// five-hour limit in force, and the other way round.
fn ends_limit(limit: Option<&ProviderLimit>, window: &str) -> bool {
    limit.is_none_or(|l| {
        window_of(limit_window(&l.text)).is_none_or(|held| window_of(window) == Some(held))
    })
}

/// Whether two usage events are the same one, by what the store keeps unique.
fn same_event(a: &UsageEvent, b: &UsageEvent) -> bool {
    (&a.name, &a.provider, &a.window, a.at) == (&b.name, &b.provider, &b.window, b.at)
}

/// What a call of `provider` for `project` said, after every call: each rate signal goes through the readings and,
/// when the call succeeded (`ok`), so does the provider's limit in force, against the time the call `started`. A
/// detection is acted on at once ([`apply`]).
pub async fn observe<S: Store>(
    st: &AppState<S>,
    project: i64,
    provider: &str,
    signals: &[RateSignal],
    started: i64,
    ok: bool,
    now: i64,
) {
    let mut found: Vec<Detected> = match st.readings.lock() {
        Ok(mut readings) => signals
            .iter()
            .filter_map(|s| readings.observe(Observation::from_signal(provider, s, now)))
            .collect(),
        Err(_) => Vec::new(),
    };
    if ok {
        let limit = st.limits.lock().ok().and_then(|l| l.get(provider).cloned());
        found.extend(limit.and_then(|l| lifted_early(&l, started, now)));
    }
    for detected in found {
        apply(st, project, detected, now).await;
    }
}

/// Act on a detected event: record it once and, only when it is new, lift the provider's limit (a used reset of the
/// limit's window), release the tasks paused by a cap or by that limit (a cap that still holds keeps them), wake
/// whoever waits for the limit and post one `usage_reset` notice to the project whose call revealed it and to every
/// project with released tasks.
pub(crate) async fn apply<S: Store>(st: &AppState<S>, project: i64, detected: Detected, now: i64) {
    let event = NewEvent {
        name: detected.kind.as_str().to_owned(),
        at: detected.at,
        provider: detected.provider.clone(),
        window: detected.window.clone(),
        source: "detected".to_owned(),
        evidence: detected.evidence.clone(),
    };
    let stored = UsageEvent::from(&event);
    let mut events = st.store.usage_events().await.unwrap_or_default();
    // Found again (a restart lost the readings): it was acted on already. The store checks it again when recording.
    if events.iter().any(|e| same_event(e, &stored)) {
        return;
    }
    let lifts = detected.kind == Kind::ResetUsed && {
        let limit = st
            .limits
            .lock()
            .ok()
            .and_then(|l| l.get(&detected.provider).cloned());
        ends_limit(limit.as_ref(), &detected.window)
    };
    // Which caps still hold once the event counts, to keep their tasks paused.
    events.push(stored);
    let mut held = HashMap::new();
    for p in st.store.projects().await.unwrap_or_default() {
        if let Some(over) = crate::usage::check_with(st, p.id, now, &events).await {
            held.insert(p.id, over);
        }
    }
    let reasons = held.iter().map(|(&p, over)| (p, over.reason())).collect();
    let limit_of = lifts.then_some(detected.provider.as_str());
    let done = match st
        .store
        .record_detected(event, limit_of, &reasons, now)
        .await
    {
        Ok(Some(done)) => done,
        Ok(None) => return,
        Err(e) => {
            crate::steps::note(format!("a detected usage event was not kept: {e}"));
            return;
        }
    };
    if lifts && let Ok(mut limits) = st.limits.lock() {
        limits.remove(&detected.provider);
    }
    // The plan's window started again: the extra usage granted for this outage ends with it.
    if lifts && detected.provider == "claude" {
        crate::outage::extra::end_window(st, now).await;
    }
    let mut released: BTreeMap<i64, usize> = BTreeMap::new();
    for task in &done.released {
        *released.entry(task.project_id).or_default() += 1;
    }
    // A cap that still holds keeps (or sets again) its reason on the project's waiting tasks.
    for (p, over) in held {
        crate::pipeline::hold_with(st, p, Some(over)).await;
    }
    for &p in released.keys() {
        // Those pauses are over: the next one is news, even for the same cap or limit.
        for kind in ["task_cap", "limit"] {
            if let Err(e) = st.store.end_project_notices(p, kind).await {
                crate::steps::note(format!("project {p}: {kind} notices not ended: {e}"));
            }
        }
        st.emit("tasks", p, json!({}));
    }
    if lifts {
        st.limit_lifted.notify_waiters();
    }
    st.pipeline.kick();
    st.emit("usage", project, json!({}));
    let mut told = released.clone();
    told.entry(project).or_default();
    for (p, count) in told {
        crate::pipeline::project_notice(
            st,
            p,
            "usage_reset",
            format!(
                "usage_reset|{}|{}|{}|{count}",
                detected.kind.as_str(),
                detected.window,
                detected.at
            ),
            format!("usage_event|{}", done.event),
        )
        .await;
    }
}

/// The key the check call is tracked under in `claude::Procs`: negative and below every task, lead, writer, direction
/// and member key, so panic stops it with the rest.
pub const PROBE_KEY: i64 = -(1 << 50);
/// How often the background check looks at the limits.
const PROBE_TICK: std::time::Duration = std::time::Duration::from_secs(60);
/// The least time between two check calls.
const PROBE_EVERY_MS: i64 = 15 * MINUTE_MS;
/// A limit with this much time left or less ends soon enough on its own.
const PROBE_MIN_LEFT_MS: i64 = 20 * MINUTE_MS;

/// The role the check call asks the runner's gate with: under a [`crate::usage::guessed_hold`] it is the one call that
/// goes through (`crate::outage::extra::admit`).
pub const PROBE_ROLE: &str = "probe";

/// Whether a check call is due: the provider's limit is dated by the provider itself, more than 20 minutes from its
/// end, and the last check was 15 minutes ago or more (or none was made). The hold on extra usage is not a provider
/// limit: the provider still answers it, charging extra usage, so a dated one is never checked. One with no time is
/// checked once each time its guess is made again ([`crate::usage::active`]), so it ends when the plan has usage and
/// never lapses on its own.
pub fn probe_due(limit: Option<&ProviderLimit>, last: Option<i64>, now: i64) -> bool {
    let Some(l) = limit else {
        return false;
    };
    if crate::usage::guessed_hold(l) {
        let guessed_at = l.until - crate::usage::GUESS_MS;
        return guessed_at > l.since && last.is_none_or(|at| at < guessed_at);
    }
    l.known
        && l.text != crate::usage::EXTRA_NOT_ALLOWED
        && l.until - now > PROBE_MIN_LEFT_MS
        && last.is_none_or(|at| now - at >= PROBE_EVERY_MS)
}

/// Make the check call when one is due at `now`, and let what it said go through [`AppState::saw_plan`]: a success
/// while a dated limit is still far off clears it as a used reset. Nothing starts while the core is shutting down or
/// while autorun is off in every project (what panic leaves). `last` is when the previous check was made; whether a
/// call was made comes back.
pub async fn probe_once<S: Store>(st: &AppState<S>, last: &mut Option<i64>, now: i64) -> bool {
    if st.pipeline.is_closing() {
        return false;
    }
    let (provider, model) = crate::providers::run_identity(crate::lead::PROBE_MODEL);
    let limit = crate::usage::active(&st.limits, &provider, now);
    if !probe_due(limit.as_ref(), *last, now) {
        return false;
    }
    if st
        .store
        .runnable_projects()
        .await
        .is_ok_and(|p| p.is_empty())
    {
        return false;
    }
    let Ok(Some(project)) = st.store.last_paused_project(now).await else {
        return false;
    };
    *last = Some(now);
    let started = crate::db::now_ms();
    let out = st.lead.probe(project).await;
    if matches!(out.error, Some(crate::claude::CallError::NotInstalled)) {
        return true;
    }
    let ok = out.error.is_none();
    st.saw_plan(project, &provider, &out.reply.rate, started, ok)
        .await;
    let note = match &out.error {
        None => "probe".to_owned(),
        Some(e) => format!("probe: {}", e.text()),
    };
    let reply = out.reply;
    st.record_run(crate::work::Run {
        project_id: project,
        role: "lead".into(),
        provider,
        // What the call was launched with, as every run of the lead is recorded.
        model,
        effort: crate::lead::PROBE_EFFORT.into(),
        tokens_in: reply.tokens_in,
        tokens_out: reply.tokens_out,
        tokens_cache: reply.tokens_cache,
        cost_usd: reply.cost_usd,
        paid_usd: reply.paid_usd,
        brief_chars: reply.context.brief_chars,
        passed_chars: reply.context.passed_chars,
        duration_ms: reply.duration_ms,
        ok,
        note: note.chars().take(300).collect(),
        started_at: started,
        ..crate::work::Run::default()
    })
    .await;
    true
}

/// Start the background check: every minute, while a dated limit of the provider is far from its end, one small call
/// tells whether the provider answers again, since nothing else calls it meanwhile and a free reset would go unseen.
pub fn spawn_probe<S: Store>(st: AppState<S>) {
    tokio::spawn(async move {
        let mut last = None;
        loop {
            tokio::time::sleep(PROBE_TICK).await;
            probe_once(&st, &mut last, crate::db::now_ms()).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_700_000_000_000;

    fn obs(
        provider: &str,
        window: &str,
        resets_at: Option<i64>,
        utilization: Option<f64>,
        at: i64,
    ) -> Observation {
        Observation {
            provider: provider.to_owned(),
            window: window.to_owned(),
            resets_at,
            utilization,
            status: "allowed".to_owned(),
            at,
        }
    }

    fn claude(window: &str, resets_at: i64, utilization: f64, at: i64) -> Observation {
        obs("claude", window, Some(resets_at), Some(utilization), at)
    }

    fn limit(known: bool, until: i64, text: &str) -> ProviderLimit {
        ProviderLimit {
            provider: "claude".to_owned(),
            until,
            known,
            text: text.to_owned(),
            since: NOW - HOUR_MS,
        }
    }

    #[test]
    fn first_reading_is_only_a_baseline() {
        let mut readings = Readings::default();
        assert_eq!(
            readings.observe(claude("five_hour", NOW + HOUR_MS, 90.0, NOW)),
            None
        );
    }

    #[test]
    fn shifted_reset_time_is_a_used_reset() {
        let mut readings = Readings::default();
        readings.observe(claude("five_hour", NOW + 2 * HOUR_MS, 60.0, NOW));
        let later = NOW + 10 * MINUTE_MS;
        let new_end = later + FIVE_HOUR_SPAN_MS;
        let found = readings
            .observe(claude("five_hour", new_end, 2.0, later))
            .expect("event");
        assert_eq!(found.kind, Kind::ResetUsed);
        assert_eq!(found.kind.as_str(), "reset_used");
        assert_eq!(
            (found.provider.as_str(), found.window.as_str()),
            ("claude", "five_hour")
        );
        assert_eq!(found.at, later);
        assert!(found.evidence.contains("60.0%") && found.evidence.contains("2.0%"));
    }

    #[test]
    fn reset_start_is_never_before_the_previous_reading() {
        let mut readings = Readings::default();
        readings.observe(claude("seven_day", NOW + DAY_MS, 80.0, NOW));
        let later = NOW + HOUR_MS;
        // The new end minus the span is a week before the previous reading.
        let found = readings
            .observe(claude("seven_day", NOW + 3 * DAY_MS, 1.0, later))
            .expect("event");
        assert_eq!(found.at, NOW);
    }

    #[test]
    fn reset_start_uses_the_span_of_the_window() {
        let mut readings = Readings::default();
        readings.observe(claude("seven_day_opus", NOW + 6 * DAY_MS, 40.0, NOW));
        let later = NOW + HOUR_MS;
        let new_end = later + SEVEN_DAY_SPAN_MS - HOUR_MS / 2;
        let found = readings
            .observe(claude("seven_day_opus", new_end, 0.0, later))
            .expect("event");
        assert_eq!(found.at, new_end - SEVEN_DAY_SPAN_MS);
    }

    #[test]
    fn unknown_window_uses_the_reading_time() {
        let mut readings = Readings::default();
        readings.observe(claude("overage", NOW + 2 * HOUR_MS, 40.0, NOW));
        let later = NOW + HOUR_MS;
        let found = readings
            .observe(claude("overage", NOW + 20 * HOUR_MS, 0.0, later))
            .expect("event");
        assert_eq!(found.at, later);
    }

    #[test]
    fn big_drop_to_almost_nothing_is_a_used_reset() {
        let mut readings = Readings::default();
        let end = NOW + 2 * HOUR_MS;
        readings.observe(claude("five_hour", end, 70.0, NOW));
        let found = readings
            .observe(claude("five_hour", end, 10.0, NOW + MINUTE_MS))
            .expect("event");
        assert_eq!(found.kind, Kind::ResetUsed);
        assert_eq!(found.at, NOW + MINUTE_MS);
    }

    #[test]
    fn big_drop_to_a_middle_value_is_a_promotion() {
        let mut readings = Readings::default();
        let end = NOW + 2 * HOUR_MS;
        readings.observe(claude("five_hour", end, 80.0, NOW));
        let found = readings
            .observe(claude("five_hour", end, 40.0, NOW + MINUTE_MS))
            .expect("event");
        assert_eq!(found.kind, Kind::Promotion);
        assert_eq!(found.kind.as_str(), "usage_promotion");
    }

    #[test]
    fn small_changes_give_no_event() {
        let mut readings = Readings::default();
        let end = NOW + 2 * HOUR_MS;
        readings.observe(claude("five_hour", end, 50.0, NOW));
        assert_eq!(
            readings.observe(claude("five_hour", end, 26.0, NOW + MINUTE_MS)),
            None
        );
        assert_eq!(
            readings.observe(claude("five_hour", end, 30.0, NOW + 2 * MINUTE_MS)),
            None
        );
        assert_eq!(
            readings.observe(claude("five_hour", end, 90.0, NOW + 3 * MINUTE_MS)),
            None
        );
    }

    #[test]
    fn normal_rollover_gives_no_event_even_when_utilization_drops() {
        for (window, span) in [
            ("five_hour", FIVE_HOUR_SPAN_MS),
            ("seven_day", SEVEN_DAY_SPAN_MS),
        ] {
            let mut readings = Readings::default();
            let end = NOW + span;
            readings.observe(claude(window, end, 90.0, end - MINUTE_MS));
            let found = readings.observe(claude(window, end + span, 0.0, end + MINUTE_MS));
            assert_eq!(found, None, "{window}");
        }
    }

    #[test]
    fn rollover_is_judged_with_a_two_minute_grace() {
        let mut readings = Readings::default();
        let end = NOW + HOUR_MS;
        readings.observe(claude("five_hour", end, 90.0, NOW));
        // The reading comes 90 seconds before the old end: still a rollover.
        assert_eq!(
            readings.observe(claude(
                "five_hour",
                end + FIVE_HOUR_SPAN_MS,
                0.0,
                end - 90_000
            )),
            None
        );
    }

    #[test]
    fn jitter_in_the_reset_time_gives_no_event() {
        let mut readings = Readings::default();
        let end = NOW + 3 * HOUR_MS;
        readings.observe(claude("five_hour", end, 50.0, NOW));
        assert_eq!(
            readings.observe(claude(
                "five_hour",
                end + 29 * MINUTE_MS,
                52.0,
                NOW + MINUTE_MS
            )),
            None
        );
        assert_eq!(
            readings.observe(claude(
                "five_hour",
                end - MINUTE_MS,
                53.0,
                NOW + 2 * MINUTE_MS
            )),
            None
        );
    }

    #[test]
    fn the_same_new_reading_seen_twice_gives_one_event() {
        let mut readings = Readings::default();
        readings.observe(claude("five_hour", NOW + 2 * HOUR_MS, 60.0, NOW));
        let later = NOW + 10 * MINUTE_MS;
        let reading = claude("five_hour", later + FIVE_HOUR_SPAN_MS, 2.0, later);
        assert!(readings.observe(reading.clone()).is_some());
        assert_eq!(
            readings.observe(Observation {
                at: later + MINUTE_MS,
                ..reading
            }),
            None
        );
    }

    #[test]
    fn missing_values_give_no_event() {
        let mut readings = Readings::default();
        let end = NOW + 2 * HOUR_MS;
        readings.observe(obs("claude", "five_hour", None, Some(90.0), NOW));
        assert_eq!(
            readings.observe(claude("five_hour", end, 0.0, NOW + MINUTE_MS)),
            None
        );
        readings.observe(obs(
            "claude",
            "five_hour",
            Some(end),
            None,
            NOW + 2 * MINUTE_MS,
        ));
        assert_eq!(
            readings.observe(claude("five_hour", end, 0.0, NOW + 3 * MINUTE_MS)),
            None
        );
    }

    #[test]
    fn other_providers_and_windows_are_never_compared() {
        let mut readings = Readings::default();
        let end = NOW + 2 * HOUR_MS;
        readings.observe(claude("five_hour", end, 90.0, NOW));
        assert_eq!(
            readings.observe(obs(
                "openai",
                "five_hour",
                Some(end + DAY_MS),
                Some(0.0),
                NOW + MINUTE_MS
            )),
            None
        );
        assert_eq!(
            readings.observe(claude("seven_day", end + DAY_MS, 0.0, NOW + MINUTE_MS)),
            None
        );
    }

    #[test]
    fn signal_becomes_an_observation() {
        let signal = RateSignal {
            window: "five_hour".to_owned(),
            status: "allowed".to_owned(),
            resets_at: Some(NOW + HOUR_MS),
            utilization: Some(12.5),
            overage: false,
        };
        let made = Observation::from_signal("claude", &signal, NOW);
        assert_eq!(
            made,
            Observation {
                status: "allowed".to_owned(),
                ..claude("five_hour", NOW + HOUR_MS, 12.5, NOW)
            }
        );
    }

    #[test]
    fn known_limit_lifted_early_is_a_used_reset() {
        let until = NOW + 3 * HOUR_MS;
        let found =
            lifted_early(&limit(true, until, "usage limit reached"), NOW, NOW).expect("event");
        assert_eq!(found.kind, Kind::ResetUsed);
        assert_eq!(
            (found.provider.as_str(), found.window.as_str(), found.at),
            ("claude", "limit", NOW)
        );
    }

    #[test]
    fn limit_text_names_the_window() {
        let until = NOW + 3 * HOUR_MS;
        let five =
            lifted_early(&limit(true, until, "5-hour limit reached"), NOW, NOW).expect("event");
        assert_eq!(five.window, "five_hour");
        let week =
            lifted_early(&limit(true, until, "Weekly limit reached"), NOW, NOW).expect("event");
        assert_eq!(week.window, "seven_day");
    }

    #[test]
    fn limit_ending_soon_is_not_lifted_early() {
        let until = NOW + 4 * MINUTE_MS;
        assert_eq!(lifted_early(&limit(true, until, "limit"), NOW, NOW), None);
        assert_eq!(
            lifted_early(
                &limit(true, NOW + 10 * MINUTE_MS, "limit"),
                NOW,
                NOW + 6 * MINUTE_MS
            ),
            None
        );
    }

    #[test]
    fn guessed_limit_never_counts_as_lifted() {
        assert_eq!(
            lifted_early(&limit(false, NOW + 3 * HOUR_MS, "limit"), NOW, NOW),
            None
        );
    }

    #[test]
    fn a_call_paid_with_extra_usage_under_its_hold_is_not_a_lift() {
        let held = limit(true, NOW + 3 * HOUR_MS, crate::usage::EXTRA_NOT_ALLOWED);
        assert_eq!(lifted_early(&held, held.since + 1, NOW), None);
    }

    #[test]
    fn call_already_running_when_the_limit_hit_is_not_a_lift() {
        let hit = limit(true, NOW + 3 * HOUR_MS, "limit");
        assert_eq!(lifted_early(&hit, hit.since - MINUTE_MS, NOW), None);
        assert_eq!(lifted_early(&hit, hit.since, NOW), None);
        assert!(lifted_early(&hit, hit.since + 1, NOW).is_some());
    }

    #[test]
    fn a_reset_ends_only_a_limit_of_its_own_window() {
        let until = NOW + HOUR_MS;
        let five = limit(true, until, "You've hit your 5-hour limit");
        let weekly = limit(true, until, "You've hit your weekly limit");
        let unnamed = limit(true, until, "rate limit");
        assert!(ends_limit(Some(&five), "five_hour"));
        assert!(!ends_limit(Some(&five), "seven_day"));
        assert!(ends_limit(Some(&weekly), "seven_day"));
        assert!(!ends_limit(Some(&weekly), "five_hour"));
        assert!(!ends_limit(Some(&five), "seven_day_opus"));
        // A limit that names no window ends on any reset, and any reset counts when no limit is in force.
        assert!(ends_limit(Some(&unnamed), "seven_day"));
        assert!(ends_limit(Some(&unnamed), "limit"));
        assert!(ends_limit(None, "seven_day"));
    }

    #[test]
    fn probe_is_not_due_without_a_dated_limit_far_from_its_end() {
        let far = limit(true, NOW + 2 * HOUR_MS, "5-hour limit reached");
        // No limit.
        assert!(!probe_due(None, None, NOW));
        // A guessed limit.
        let guessed = limit(false, NOW + 2 * HOUR_MS, "limit");
        assert!(!probe_due(Some(&guessed), None, NOW));
        // Under 20 minutes left, with a check 5 minutes ago.
        let soon = limit(true, NOW + 19 * MINUTE_MS, "limit");
        assert!(!probe_due(Some(&soon), Some(NOW - 5 * MINUTE_MS), NOW));
        assert!(!probe_due(Some(&soon), None, NOW));
        // Exactly 20 minutes left is still too close.
        let edge = limit(true, NOW + 20 * MINUTE_MS, "limit");
        assert!(!probe_due(Some(&edge), None, NOW));
        // A check 14 minutes ago is too recent.
        assert!(!probe_due(Some(&far), Some(NOW - 14 * MINUTE_MS), NOW));
        // The hold on extra usage, dated by the provider.
        let extra = limit(true, NOW + 2 * HOUR_MS, crate::usage::EXTRA_NOT_ALLOWED);
        assert!(!probe_due(Some(&extra), None, NOW));
    }

    #[test]
    fn a_hold_on_extra_usage_with_no_time_is_checked_once_each_time_it_is_guessed_again() {
        use crate::usage::{EXTRA_NOT_ALLOWED, GUESS_MS, Limits, active};
        let limits = Limits::default();
        // Just held: its first guess comes from the call that was charged, so nothing is checked yet.
        let first = ProviderLimit {
            since: NOW,
            ..limit(false, NOW + GUESS_MS, EXTRA_NOT_ALLOWED)
        };
        limits
            .lock()
            .unwrap()
            .insert("claude".into(), first.clone());
        assert!(!probe_due(Some(&first), None, NOW));
        // Its guess ran out: it is guessed again, and one check call is due, made once.
        let later = NOW + 2 * GUESS_MS;
        let again = active(&limits, "claude", later).unwrap();
        assert!(probe_due(Some(&again), None, later));
        assert!(probe_due(Some(&again), Some(later - MINUTE_MS), later));
        assert!(!probe_due(Some(&again), Some(later), later + MINUTE_MS));
        // The next guess brings the next check.
        let next = active(&limits, "claude", again.until + 60_000).unwrap();
        assert!(probe_due(Some(&next), Some(later), again.until + 60_000));
    }

    #[test]
    fn probe_is_due_for_a_dated_limit_far_from_its_end_and_no_recent_check() {
        let far = limit(true, NOW + 2 * HOUR_MS, "5-hour limit reached");
        assert!(probe_due(Some(&far), None, NOW));
        assert!(probe_due(Some(&far), Some(NOW - 15 * MINUTE_MS), NOW));
        assert!(probe_due(Some(&far), Some(NOW - 3 * HOUR_MS), NOW));
    }
}
