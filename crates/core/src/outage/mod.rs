//! What a call does when its model's usage runs out. The owner's `usage.when_out` lists the ways to go on, in order:
//! wait for the renewal, move to a local model, move to another provider's model, or pay for extra usage (under a cap
//! and the owner's two yeses). The first that applies wins and every one passed over says why. Everything here is
//! pure: the caller gathers a [`Snapshot`] of the world and acts on the [`Route`] that [`route`] answers. The owner's
//! two yeses to extra usage, and what a call on it may spend, are in [`extra`].

pub mod extra;
pub mod gather;
mod store;
#[cfg(test)]
mod tests;

pub use store::{ExtraGrant, ExtraStore, Shift};

use serde::{Deserialize, Serialize};

/// One way to go on when usage runs out, as `usage.when_out` spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    Wait,
    Local,
    Provider,
    Extra,
}

impl Way {
    pub fn as_str(self) -> &'static str {
        match self {
            Way::Wait => "wait",
            Way::Local => "local",
            Way::Provider => "provider",
            Way::Extra => "extra",
        }
    }

    pub fn parse(s: &str) -> Option<Way> {
        [Way::Wait, Way::Local, Way::Provider, Way::Extra]
            .into_iter()
            .find(|w| w.as_str() == s)
    }
}

/// Why a provider is out of usage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The provider's own limit.
    Limit,
    /// A cap the owner set.
    Cap,
}

/// The role's provider has no usage left.
#[derive(Debug, Clone, PartialEq)]
pub struct Out {
    pub provider: String,
    /// When usage comes back, in ms, when it is known.
    pub until: Option<i64>,
    pub why: Cause,
    /// Whether extra usage could cross this limit; false for a cap the owner set.
    pub overage_possible: bool,
}

/// A local model a call could move to.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalCandidate {
    pub model_ref: String,
    /// Ollama is up and the model is pulled.
    pub ready: bool,
    /// Whether it refuses some work.
    pub restricted: bool,
    pub tier: u8,
    pub vetoed: bool,
}

/// A model of another provider a call could move to.
#[derive(Debug, Clone, PartialEq)]
pub struct OtherCandidate {
    pub model_ref: String,
    /// The provider has a key.
    pub connected: bool,
    /// The provider is out of usage too.
    pub limited: bool,
    /// Whether it runs with tools.
    pub tools: bool,
    /// Whether each call costs money.
    pub paid_by_use: bool,
    pub vetoed: bool,
    /// Why the money rules refuse a paid call, when they do.
    pub money_refuses: Option<String>,
}

/// Where the owner's two yeses to extra usage stand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grant {
    /// Never asked.
    None,
    /// Asked, no answer yet.
    Asked,
    /// One yes; the second is still due.
    FirstYes,
    /// Two yeses: extra usage may be spent, up to `left_usd`.
    Armed { left_usd: f64 },
    /// The owner took it back.
    Revoked,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExtraState {
    pub grant: Grant,
    /// The account can charge extra usage at all.
    pub account_overage: bool,
    /// Why the money rules refuse extra usage, when they do.
    pub money_refuses: Option<String>,
    /// `usage.extra_cap_usd`.
    pub cap_usd: f64,
    /// What one extra call holds back before it runs.
    pub reservation_usd: f64,
    /// A call on extra usage is running: its cost is not known yet.
    pub extra_call_running: bool,
}

/// What the caller gathers about one call before asking [`route`].
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// None when the role's provider has usage.
    pub out: Option<Out>,
    /// The role follows `usage.when_out` for its own calls.
    pub role_follows: bool,
    /// The call needs a model that runs with tools.
    pub needs_tools: bool,
    /// The work is something a restricted model would refuse.
    pub unrestricted: bool,
    pub locals: Vec<LocalCandidate>,
    /// `usage.local_model` when it is not `auto`.
    pub local_pick: Option<String>,
    /// In the order of `usage.other_models`.
    pub others: Vec<OtherCandidate>,
    pub extra: ExtraState,
}

/// What to do with the call.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    /// Not out: run as planned.
    Stay,
    /// Hold it until usage comes back.
    Wait { until: Option<i64> },
    /// Run it on another model: `way` is `Local` or `Provider`.
    Move { way: Way, model: String },
    /// Run it on extra usage, with this much left to spend.
    Extra { left_usd: f64 },
    /// The owner must be asked for the two yeses; the work waits for them.
    AskExtra,
    /// The owner was asked and has not given both yeses: wait for them.
    AwaitExtra,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub pick: Pick,
    /// The ways passed over before the pick, in order, each with its reason.
    pub skipped: Vec<(Way, String)>,
}

/// The first of `ways` that applies. When none does the call waits, since nothing else can run it.
pub fn route(ways: &[Way], s: &Snapshot) -> Route {
    let Some(out) = &s.out else {
        return Route {
            pick: Pick::Stay,
            skipped: Vec::new(),
        };
    };
    let wait = Pick::Wait { until: out.until };
    let mut skipped = Vec::new();
    if s.role_follows {
        for &way in ways {
            let tried = match way {
                Way::Wait => Ok(wait.clone()),
                Way::Local => local(s).map(|model| Pick::Move { way, model }),
                Way::Provider => provider(s).map(|model| Pick::Move { way, model }),
                Way::Extra => extra(out, &s.extra),
            };
            match tried {
                Ok(pick) => return Route { pick, skipped },
                Err(why) => skipped.push((way, why)),
            }
        }
    }
    Route {
        pick: wait,
        skipped,
    }
}

/// The items that pass `ok`, or `why` when none does.
fn keep<T>(
    items: Vec<&T>,
    ok: impl Fn(&T) -> bool,
    why: impl Into<String>,
) -> Result<Vec<&T>, String> {
    let kept: Vec<&T> = items.into_iter().filter(|i| ok(i)).collect();
    if kept.is_empty() {
        Err(why.into())
    } else {
        Ok(kept)
    }
}

fn local(s: &Snapshot) -> Result<String, String> {
    match &s.local_pick {
        Some(pinned) => pinned_local(pinned, s),
        None => best_local(s),
    }
}

/// The model the owner chose, or why it cannot run the call: another one is never put in its place.
fn pinned_local(pinned: &str, s: &Snapshot) -> Result<String, String> {
    let Some(c) = s.locals.iter().find(|c| c.model_ref == pinned) else {
        return Err(format!("{pinned} is not a local model that is installed"));
    };
    if !c.ready {
        Err(format!(
            "{pinned} is not ready: Ollama is down or the model is not pulled"
        ))
    } else if c.vetoed {
        Err(format!("{pinned} is vetoed"))
    } else if s.unrestricted && c.restricted {
        Err(format!(
            "{pinned} refuses some work and this work needs a model that refuses nothing"
        ))
    } else {
        Ok(c.model_ref.clone())
    }
}

/// The most capable local model that is ready and not vetoed. Work that needs an unrestricted model gets only
/// those; other work keeps them free by taking a restricted one first.
fn best_local(s: &Snapshot) -> Result<String, String> {
    let ready = keep(
        s.locals.iter().collect(),
        |c| c.ready,
        "Ollama is down or no local model is pulled",
    )?;
    let allowed = keep(
        ready,
        |c| !c.vetoed,
        "every local model that is ready is vetoed",
    )?;
    let fits = if s.unrestricted {
        keep(
            allowed,
            |c| !c.restricted,
            "no local model that is ready refuses nothing, and this work needs one",
        )?
    } else {
        let restricted: Vec<&LocalCandidate> =
            allowed.iter().copied().filter(|c| c.restricted).collect();
        if restricted.is_empty() {
            allowed
        } else {
            restricted
        }
    };
    // The first of the best tier, so the order of the list breaks ties.
    let best = fits
        .into_iter()
        .reduce(|best, c| if c.tier > best.tier { c } else { best });
    best.map(|c| c.model_ref.clone())
        .ok_or_else(|| "no local model".to_owned())
}

/// The first model of another provider that can take the call.
fn provider(s: &Snapshot) -> Result<String, String> {
    if s.others.is_empty() {
        return Err("no model is set in usage.other_models".to_owned());
    }
    let all = s.others.iter().collect();
    let capable = if s.needs_tools {
        keep(all, |c| c.tools, "no other provider runs tools")?
    } else {
        all
    };
    let connected = keep(capable, |c| c.connected, "no other provider is connected")?;
    let free = keep(
        connected,
        |c| !c.limited,
        "every other provider is out of usage too",
    )?;
    let allowed = keep(free, |c| !c.vetoed, "every other model is vetoed")?;
    let refusal = allowed
        .iter()
        .find_map(|c| c.money_refuses.clone())
        .unwrap_or_default();
    let affordable = keep(
        allowed,
        |c| !c.paid_by_use || c.money_refuses.is_none(),
        refusal,
    )?;
    affordable
        .first()
        .map(|c| c.model_ref.clone())
        .ok_or_else(|| "no other model".to_owned())
}

/// Extra usage: asked for with two yeses, spent only under the cap. The checks that no yes can change come first, so
/// nobody is asked for money that could not be spent.
fn extra(out: &Out, e: &ExtraState) -> Result<Pick, String> {
    // A cap the owner set is never crossed by paying more: nothing about extra usage is asked or spent under it.
    if out.why == Cause::Cap {
        return Err("extra usage never crosses a cap the owner set".to_owned());
    }
    if e.cap_usd <= 0.0 {
        return Err("the extra usage cap is 0".to_owned());
    }
    if !e.account_overage {
        return Err("the account cannot charge extra usage".to_owned());
    }
    if !out.overage_possible {
        return Err("extra usage cannot cross this limit".to_owned());
    }
    if let Some(why) = &e.money_refuses {
        return Err(why.clone());
    }
    if e.cap_usd < e.reservation_usd {
        return Err("the extra usage cap does not cover one call".to_owned());
    }
    if e.extra_call_running {
        return Err("a call on extra usage is already running".to_owned());
    }
    match e.grant {
        Grant::None => Ok(Pick::AskExtra),
        Grant::Asked | Grant::FirstYes => Ok(Pick::AwaitExtra),
        Grant::Revoked => Err("the owner took extra usage back".to_owned()),
        // A cap lowered after the two yeses binds at once.
        Grant::Armed { left_usd } if left_usd.min(e.cap_usd) >= e.reservation_usd => {
            Ok(Pick::Extra {
                left_usd: left_usd.min(e.cap_usd),
            })
        }
        Grant::Armed { .. } => Err("the extra usage granted is spent".to_owned()),
    }
}
