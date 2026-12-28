//! Usage caps (record 0003): the product default, the user's global cap, a project's own cap, and temporary caps
//! that end on a date or when something happens (such as a free reset being used). An ended cap simply stops
//! applying, so the fixed caps come back without anyone cleaning up.

use serde::Serialize;

/// The cap when the user has set none.
pub const PRODUCT_DEFAULT_PCT: f64 = 100.0;

/// One row of `usage_caps` for one usage window.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow, Serialize)]
pub struct CapRule {
    pub id: i64,
    /// None = the user's global cap.
    pub project_id: Option<i64>,
    pub pct: f64,
    /// Only the owner sets it: lets this cap go above the global one.
    pub may_exceed_global: bool,
    pub starts_at: i64,
    pub ends_at: Option<i64>,
    pub ends_on_event: Option<String>,
}

/// Something that happened to the account, such as `reset_used`.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow, Serialize)]
pub struct UsageEvent {
    pub name: String,
    pub at: i64,
    /// The provider it was about; empty when it is about the account as a whole.
    pub provider: String,
    /// The window it was about (`five_hour`, `weekly`); empty: every window.
    pub window: String,
    /// `manual` when the owner said it, `detected` when Murmuria saw it.
    pub source: String,
    /// What showed it, for a detected event.
    pub evidence: String,
}

/// An event to store ([`crate::db::CapStore::record_usage_event`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEvent {
    pub name: String,
    pub at: i64,
    pub provider: String,
    pub window: String,
    pub source: String,
    pub evidence: String,
}

impl NewEvent {
    /// What the owner reports by hand: about the account as a whole.
    pub fn manual(name: &str, at: i64) -> Self {
        Self {
            name: name.to_owned(),
            at,
            provider: String::new(),
            window: String::new(),
            source: "manual".to_owned(),
            evidence: String::new(),
        }
    }
}

impl From<&NewEvent> for UsageEvent {
    /// The event as it reads once stored.
    fn from(e: &NewEvent) -> Self {
        Self {
            name: e.name.clone(),
            at: e.at,
            provider: e.provider.clone(),
            window: e.window.clone(),
            source: e.source.clone(),
            evidence: e.evidence.clone(),
        }
    }
}

impl CapRule {
    fn temporary(&self) -> bool {
        self.ends_at.is_some() || self.ends_on_event.is_some()
    }

    /// Started, not past its end date, and its end event has not happened since it started.
    fn live(&self, events: &[UsageEvent], now: i64) -> bool {
        self.starts_at <= now
            && self.ends_at.is_none_or(|end| now < end)
            && self.ends_on_event.as_deref().is_none_or(|name| {
                !events
                    .iter()
                    .any(|e| e.name == name && self.starts_at <= e.at && e.at <= now)
            })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CapSource {
    ProductDefault,
    Global {
        rule: i64,
    },
    Project {
        rule: i64,
    },
    Temporary {
        rule: i64,
        ends_at: Option<i64>,
        ends_on_event: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EffectiveCap {
    pub pct: f64,
    pub source: CapSource,
    /// The cap is above the user's global one (allowed by the owner): the interface says so.
    pub above_global: bool,
    /// The rule asked for more than the global cap without the owner's permission, so the global applies.
    pub clamped: bool,
}

/// The newest of the matching rules.
fn newest<'a>(rules: impl Iterator<Item = &'a CapRule>) -> Option<&'a CapRule> {
    rules.max_by_key(|r| (r.starts_at, r.id))
}

/// The cap that applies to `project` now. A live temporary cap wins (the project's over a global one), then the
/// project's fixed cap, then the global one, then the product default.
pub fn effective(rules: &[CapRule], events: &[UsageEvent], project: i64, now: i64) -> EffectiveCap {
    let live: Vec<&CapRule> = rules.iter().filter(|r| r.live(events, now)).collect();
    let mine = |r: &&&CapRule| r.project_id == Some(project);
    let global_rule = newest(
        live.iter()
            .copied()
            .filter(|r| r.project_id.is_none() && !r.temporary()),
    );
    let global = global_rule.map_or(PRODUCT_DEFAULT_PCT, |r| r.pct);
    let fit = |r: &CapRule, source: CapSource| {
        if r.pct > global && !r.may_exceed_global {
            EffectiveCap {
                pct: global,
                source,
                above_global: false,
                clamped: true,
            }
        } else {
            EffectiveCap {
                pct: r.pct,
                source,
                above_global: r.pct > global,
                clamped: false,
            }
        }
    };
    let temporaries = || live.iter().filter(|r| r.temporary());
    let temporary = newest(temporaries().filter(mine).copied())
        .or_else(|| newest(temporaries().filter(|r| r.project_id.is_none()).copied()));
    if let Some(t) = temporary {
        let source = CapSource::Temporary {
            rule: t.id,
            ends_at: t.ends_at,
            ends_on_event: t.ends_on_event.clone(),
        };
        return fit(t, source);
    }
    if let Some(p) = newest(live.iter().filter(mine).filter(|r| !r.temporary()).copied()) {
        return fit(p, CapSource::Project { rule: p.id });
    }
    match global_rule {
        Some(g) => EffectiveCap {
            pct: g.pct,
            source: CapSource::Global { rule: g.id },
            above_global: false,
            clamped: false,
        },
        None => EffectiveCap {
            pct: global,
            source: CapSource::ProductDefault,
            above_global: false,
            clamped: false,
        },
    }
}

/// The cap `project` keeps once no temporary one is left (0 for no project: the global one).
pub fn fixed(rules: &[CapRule], project: i64, now: i64) -> f64 {
    let lasting: Vec<CapRule> = rules.iter().filter(|r| !r.temporary()).cloned().collect();
    effective(&lasting, &[], project, now).pct
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_000_000_000;
    const HOUR: i64 = 3_600_000;
    const ALPHA: i64 = 3;
    const OTHER: i64 = 2;

    fn event(name: &str, at: i64, source: &str) -> UsageEvent {
        UsageEvent {
            name: name.into(),
            at,
            provider: String::new(),
            window: String::new(),
            source: source.into(),
            evidence: String::new(),
        }
    }

    fn rule(id: i64, project_id: Option<i64>, pct: f64) -> CapRule {
        CapRule {
            id,
            project_id,
            pct,
            may_exceed_global: false,
            starts_at: NOW - 10 * HOUR,
            ends_at: None,
            ends_on_event: None,
        }
    }

    /// Layered caps: 60 % for everything, 75 % for Alpha (allowed above the global), and 100 % for Alpha until a
    /// date or the `reset_used` event.
    fn layered() -> Vec<CapRule> {
        vec![
            rule(1, None, 60.0),
            CapRule {
                may_exceed_global: true,
                ..rule(2, Some(ALPHA), 75.0)
            },
            CapRule {
                may_exceed_global: true,
                starts_at: NOW - HOUR,
                ends_at: Some(NOW + HOUR),
                ends_on_event: Some("reset_used".into()),
                ..rule(3, Some(ALPHA), 100.0)
            },
        ]
    }

    #[test]
    fn with_nothing_set_the_product_default_is_100() {
        let c = effective(&[], &[], OTHER, NOW);
        assert_eq!((c.pct, c.source), (100.0, CapSource::ProductDefault));
    }

    #[test]
    fn the_fixed_cap_is_the_one_left_when_the_temporary_one_ends() {
        assert_eq!(fixed(&layered(), ALPHA, NOW), 75.0);
        assert_eq!(fixed(&layered(), OTHER, NOW), 60.0);
        assert_eq!(fixed(&layered(), 0, NOW), 60.0);
        assert_eq!(fixed(&[], 0, NOW), 100.0);
    }

    #[test]
    fn layered_caps_one_by_one() {
        let c = effective(&layered(), &[], ALPHA, NOW);
        assert_eq!(c.pct, 100.0);
        assert!(c.above_global && !c.clamped);
        assert!(matches!(c.source, CapSource::Temporary { rule: 3, .. }));
        assert_eq!(
            effective(&layered(), &[], OTHER, NOW).source,
            CapSource::Global { rule: 1 }
        );
        assert_eq!(effective(&layered(), &[], OTHER, NOW).pct, 60.0);
    }

    #[test]
    fn a_temporary_cap_ends_on_its_date_or_on_its_event() {
        let later = effective(&layered(), &[], ALPHA, NOW + HOUR);
        assert_eq!(
            (later.pct, later.source),
            (75.0, CapSource::Project { rule: 2 })
        );
        let used = [event("reset_used", NOW - 60_000, "manual")];
        assert_eq!(effective(&layered(), &used, ALPHA, NOW).pct, 75.0);
    }

    #[test]
    fn an_event_from_before_the_cap_started_does_not_end_it() {
        let old = [event("reset_used", NOW - 5 * HOUR, "manual")];
        assert_eq!(effective(&layered(), &old, ALPHA, NOW).pct, 100.0);
    }

    #[test]
    fn a_detected_reset_ends_the_same_caps_as_a_manual_one() {
        let seen = [UsageEvent {
            provider: "claude".into(),
            window: "five_hour".into(),
            evidence: "reset used".into(),
            ..event("reset_used", NOW - 60_000, "detected")
        }];
        assert_eq!(effective(&layered(), &seen, ALPHA, NOW).pct, 75.0);
        let other = [event("usage_promotion", NOW - 60_000, "detected")];
        assert_eq!(effective(&layered(), &other, ALPHA, NOW).pct, 100.0);
    }

    #[test]
    fn above_the_global_without_permission_is_clamped() {
        let rules = [rule(1, None, 70.0), rule(2, Some(OTHER), 90.0)];
        let c = effective(&rules, &[], OTHER, NOW);
        assert_eq!((c.pct, c.clamped, c.above_global), (70.0, true, false));
    }

    #[test]
    fn zero_means_no_usage_for_that_project() {
        let rules = [rule(1, None, 70.0), rule(2, Some(OTHER), 0.0)];
        assert_eq!(effective(&rules, &[], OTHER, NOW).pct, 0.0);
    }

    #[test]
    fn a_global_temporary_cap_applies_to_all_but_a_projects_own_one_wins() {
        let mut rules = vec![CapRule {
            ends_at: Some(NOW + HOUR),
            ..rule(1, None, 40.0)
        }];
        assert_eq!(effective(&rules, &[], OTHER, NOW).pct, 40.0);
        rules.push(CapRule {
            ends_at: Some(NOW + HOUR),
            ..rule(2, Some(OTHER), 30.0)
        });
        assert_eq!(effective(&rules, &[], OTHER, NOW).pct, 30.0);
        assert_eq!(effective(&rules, &[], ALPHA, NOW).pct, 40.0);
    }

    #[test]
    fn a_cap_that_has_not_started_does_not_apply_and_the_newest_fixed_one_wins() {
        let rules = [
            rule(1, None, 60.0),
            CapRule {
                starts_at: NOW - HOUR,
                ..rule(2, None, 60.0)
            },
            CapRule {
                starts_at: NOW + HOUR,
                ..rule(3, None, 10.0)
            },
        ];
        assert_eq!(
            effective(&rules, &[], OTHER, NOW).source,
            CapSource::Global { rule: 2 }
        );
    }
}
