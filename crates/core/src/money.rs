//! Real money. Every run says two amounts: what it would cost paid by use (`cost_usd`, an estimate at list prices) and
//! what was really charged (`paid_usd`). The Claude plan and local models charge nothing more; a provider paid by use,
//! an API key or the plan's extra usage do. What is really charged has a monthly limit of its own, for the whole of
//! Murmuria: 0, the default, means nothing may be charged at all.

use jiff::tz::TimeZone;
use serde::Serialize;

use crate::api::{AppState, Store};
use crate::db::now_ms;
use crate::settings;

/// The setting with the most that may be charged in a calendar month, in US dollars.
pub const CAP_KEY: &str = "money.month_cap_usd";

/// This month's real money: the limit and what was charged so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Money {
    pub month_cap_usd: f64,
    pub month_paid_usd: f64,
}

impl Money {
    /// Why a call that is paid by use may not start now; None when it may.
    pub fn refuses(&self) -> Option<String> {
        if self.month_cap_usd <= 0.0 {
            return Some(
                "This model is paid by use and paying is off: set a monthly limit under Real money in Settings, or \
                 pick a model of the plan or a local one"
                    .into(),
            );
        }
        (self.month_paid_usd >= self.month_cap_usd).then(|| {
            format!(
                "This month's limit of real money is reached: {:.2} of {:.2} USD. Raise it in Settings, or pick a \
                 model of the plan or a local one",
                self.month_paid_usd, self.month_cap_usd
            )
        })
    }

    /// What may still be charged this month, in US dollars.
    pub fn left_usd(&self) -> f64 {
        (self.month_cap_usd - self.month_paid_usd).max(0.0)
    }
}

/// The start of the local calendar month `now` is in, in ms.
pub fn month_start(now: i64, tz: &TimeZone) -> i64 {
    jiff::Timestamp::from_millisecond(now)
        .ok()
        .and_then(|ts| {
            let first = ts.to_zoned_datetime(tz.clone()).date().first_of_month();
            first.at(0, 0, 0, 0).to_zoned_datetime(tz.clone()).ok()
        })
        .map_or(now, |z| z.timestamp().as_millisecond())
}

/// The limit and what was charged this month, as stored.
pub async fn read<S: Store>(st: &AppState<S>, now: i64) -> Result<Money, sqlx::Error> {
    let global = st.store.settings(None).await?;
    let month_cap_usd = settings::effective(&global, &[])
        .iter()
        .find(|e| e.key == CAP_KEY)
        .and_then(|e| e.value.as_f64())
        .unwrap_or(0.0);
    let from = month_start(now, &TimeZone::system());
    Ok(Money {
        month_cap_usd,
        month_paid_usd: st.store.paid_since(from).await?,
    })
}

/// Tell the runners what may be charged now: they ask before every call that is paid by use. When it cannot be read,
/// nothing may.
pub async fn refresh<S: Store>(st: &AppState<S>) {
    let now = read(st, now_ms()).await.unwrap_or_default();
    if let Ok(mut m) = st.models.money.lock() {
        *m = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_charged_without_a_limit_nor_past_it() {
        let money = |cap, paid| Money {
            month_cap_usd: cap,
            month_paid_usd: paid,
        };
        assert!(
            Money::default()
                .refuses()
                .unwrap()
                .contains("paying is off")
        );
        assert!(money(10.0, 3.0).refuses().is_none());
        let over = money(10.0, 10.0).refuses().unwrap();
        assert!(over.contains("10.00 of 10.00 USD"), "{over}");
        assert_eq!(money(10.0, 3.0).left_usd(), 7.0);
        assert_eq!(money(10.0, 12.0).left_usd(), 0.0, "never below nothing");
    }

    #[test]
    fn a_month_starts_on_its_first_local_midnight() {
        let tz = TimeZone::get("Europe/Madrid").unwrap();
        let ms = |s: &str| s.parse::<jiff::Timestamp>().unwrap().as_millisecond();
        assert_eq!(
            month_start(ms("2026-12-26T18:00:00Z"), &tz),
            ms("2026-11-30T23:00:00Z")
        );
        // Already January in Madrid.
        assert_eq!(
            month_start(ms("2026-12-31T23:30:00Z"), &tz),
            ms("2026-12-31T23:00:00Z")
        );
    }
}
