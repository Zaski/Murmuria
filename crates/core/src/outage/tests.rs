//! The route when usage runs out: each way, their order, every reason for passing one over and the rules of extra
//! usage.

use super::*;

const WAIT: Way = Way::Wait;
const LOCAL: Way = Way::Local;
const PROVIDER: Way = Way::Provider;
const EXTRA: Way = Way::Extra;

fn local_model(model_ref: &str, restricted: bool, tier: u8) -> LocalCandidate {
    LocalCandidate {
        model_ref: model_ref.to_owned(),
        ready: true,
        restricted,
        tier,
        vetoed: false,
    }
}

fn other(model_ref: &str) -> OtherCandidate {
    OtherCandidate {
        model_ref: model_ref.to_owned(),
        connected: true,
        limited: false,
        tools: true,
        paid_by_use: false,
        vetoed: false,
        money_refuses: None,
    }
}

/// A call whose provider ran out until 5000, with nothing else to go to and extra usage never asked for.
fn out() -> Snapshot {
    Snapshot {
        out: Some(Out {
            provider: "claude".to_owned(),
            until: Some(5000),
            why: Cause::Limit,
            overage_possible: true,
        }),
        role_follows: true,
        needs_tools: true,
        unrestricted: false,
        locals: Vec::new(),
        local_pick: None,
        others: Vec::new(),
        extra: ExtraState {
            grant: Grant::None,
            account_overage: true,
            money_refuses: None,
            cap_usd: 10.0,
            reservation_usd: 1.0,
            extra_call_running: false,
        },
    }
}

fn armed(left_usd: f64) -> Snapshot {
    let mut s = out();
    s.extra.grant = Grant::Armed { left_usd };
    s
}

fn skipped_for(r: &Route, way: Way) -> &str {
    r.skipped
        .iter()
        .find(|(w, _)| *w == way)
        .map(|(_, why)| why.as_str())
        .unwrap_or_else(|| panic!("{way:?} was not skipped: {r:?}"))
}

fn moved(way: Way, model: &str) -> Pick {
    Pick::Move {
        way,
        model: model.to_owned(),
    }
}

#[test]
fn ways_are_spelled_as_the_setting_spells_them() {
    for (way, text) in [
        (WAIT, "wait"),
        (LOCAL, "local"),
        (PROVIDER, "provider"),
        (EXTRA, "extra"),
    ] {
        assert_eq!(way.as_str(), text);
        assert_eq!(Way::parse(text), Some(way));
        assert_eq!(serde_json::to_value(way).unwrap(), text);
    }
    assert_eq!(Way::parse("Wait"), None);
    assert_eq!(Way::parse(""), None);
}

#[test]
fn a_call_with_usage_stays_whatever_the_ways() {
    let mut s = out();
    s.out = None;
    s.locals = vec![local_model("ollama:a", true, 3)];
    let r = route(&[LOCAL, WAIT], &s);
    assert_eq!(
        r,
        Route {
            pick: Pick::Stay,
            skipped: Vec::new()
        }
    );
}

#[test]
fn a_role_that_does_not_follow_waits_without_trying_anything() {
    let mut s = out();
    s.role_follows = false;
    s.locals = vec![local_model("ollama:a", true, 3)];
    let r = route(&[LOCAL, EXTRA, WAIT], &s);
    assert_eq!(r.pick, Pick::Wait { until: Some(5000) });
    assert!(r.skipped.is_empty());
}

#[test]
fn wait_stops_the_walk_so_what_follows_it_never_runs() {
    let mut s = out();
    s.locals = vec![local_model("ollama:a", true, 3)];
    let r = route(&[WAIT, LOCAL], &s);
    assert_eq!(r.pick, Pick::Wait { until: Some(5000) });
    assert!(r.skipped.is_empty());
}

#[test]
fn with_nothing_that_applies_the_call_waits_and_the_reasons_are_kept() {
    let mut s = out();
    s.out.as_mut().unwrap().until = None;
    let r = route(&[LOCAL, PROVIDER], &s);
    assert_eq!(r.pick, Pick::Wait { until: None });
    assert_eq!(
        r.skipped.iter().map(|(w, _)| *w).collect::<Vec<_>>(),
        [LOCAL, PROVIDER]
    );
}

#[test]
fn the_first_way_that_applies_wins_in_the_order_given() {
    let mut s = out();
    s.locals = vec![local_model("ollama:a", true, 3)];
    s.others = vec![other("openai:gpt-5")];
    let local_first = route(&[LOCAL, PROVIDER, WAIT], &s);
    assert_eq!(local_first.pick, moved(LOCAL, "ollama:a"));
    assert!(local_first.skipped.is_empty());
    let provider_first = route(&[PROVIDER, LOCAL, WAIT], &s);
    assert_eq!(provider_first.pick, moved(PROVIDER, "openai:gpt-5"));
    // A way that does not apply is passed over for the next.
    s.locals.clear();
    let r = route(&[LOCAL, PROVIDER, WAIT], &s);
    assert_eq!(r.pick, moved(PROVIDER, "openai:gpt-5"));
    assert_eq!(r.skipped.len(), 1);
    assert_eq!(r.skipped[0].0, LOCAL);
}

#[test]
fn auto_takes_the_most_capable_ready_local_model_and_the_list_order_breaks_ties() {
    let mut s = out();
    s.locals = vec![
        local_model("ollama:small", true, 2),
        local_model("ollama:big", true, 4),
        local_model("ollama:twin", true, 4),
    ];
    assert_eq!(route(&[LOCAL], &s).pick, moved(LOCAL, "ollama:big"));
}

#[test]
fn auto_leaves_out_local_models_that_are_not_ready_or_vetoed() {
    let mut s = out();
    let mut down = local_model("ollama:down", true, 5);
    down.ready = false;
    let mut vetoed = local_model("ollama:vetoed", true, 4);
    vetoed.vetoed = true;
    s.locals = vec![down, vetoed, local_model("ollama:ok", true, 1)];
    assert_eq!(route(&[LOCAL], &s).pick, moved(LOCAL, "ollama:ok"));
}

#[test]
fn restricted_work_keeps_the_unrestricted_models_free_but_falls_back_to_them() {
    let mut s = out();
    s.locals = vec![
        local_model("ollama:open", false, 5),
        local_model("ollama:guarded", true, 2),
    ];
    assert_eq!(route(&[LOCAL], &s).pick, moved(LOCAL, "ollama:guarded"));
    s.locals.pop();
    assert_eq!(route(&[LOCAL], &s).pick, moved(LOCAL, "ollama:open"));
}

#[test]
fn unrestricted_work_only_goes_to_an_unrestricted_local_model() {
    let mut s = out();
    s.unrestricted = true;
    s.locals = vec![
        local_model("ollama:guarded", true, 5),
        local_model("ollama:open", false, 2),
    ];
    assert_eq!(route(&[LOCAL], &s).pick, moved(LOCAL, "ollama:open"));
    s.locals.pop();
    let r = route(&[LOCAL], &s);
    assert!(matches!(r.pick, Pick::Wait { .. }));
    assert!(skipped_for(&r, LOCAL).contains("refuses nothing"));
}

#[test]
fn a_pinned_local_model_is_used_even_when_another_is_more_capable() {
    let mut s = out();
    s.local_pick = Some("ollama:small".to_owned());
    s.locals = vec![
        local_model("ollama:big", true, 5),
        local_model("ollama:small", true, 1),
    ];
    assert_eq!(route(&[LOCAL], &s).pick, moved(LOCAL, "ollama:small"));
}

#[test]
fn a_pinned_local_model_that_cannot_run_the_call_is_skipped_not_replaced() {
    let mut s = out();
    s.local_pick = Some("ollama:pinned".to_owned());
    s.locals = vec![local_model("ollama:other", true, 5)];
    assert!(
        skipped_for(&route(&[LOCAL], &s), LOCAL).contains("not a local model that is installed")
    );

    let mut down = local_model("ollama:pinned", true, 1);
    down.ready = false;
    s.locals.push(down);
    assert!(skipped_for(&route(&[LOCAL], &s), LOCAL).contains("not ready"));

    s.locals[1].ready = true;
    s.locals[1].vetoed = true;
    assert!(skipped_for(&route(&[LOCAL], &s), LOCAL).contains("vetoed"));

    s.locals[1].vetoed = false;
    s.unrestricted = true;
    assert!(skipped_for(&route(&[LOCAL], &s), LOCAL).contains("refuses some work"));
    // Every case above ended waiting, never on the other model.
    assert!(matches!(route(&[LOCAL], &s).pick, Pick::Wait { .. }));
}

#[test]
fn local_says_why_it_was_skipped() {
    let mut s = out();
    assert!(
        skipped_for(&route(&[LOCAL], &s), LOCAL)
            .contains("Ollama is down or no local model is pulled")
    );

    let mut down = local_model("ollama:a", true, 1);
    down.ready = false;
    s.locals = vec![down];
    assert!(skipped_for(&route(&[LOCAL], &s), LOCAL).contains("Ollama is down"));

    let mut vetoed = local_model("ollama:b", true, 1);
    vetoed.vetoed = true;
    s.locals = vec![vetoed];
    assert!(skipped_for(&route(&[LOCAL], &s), LOCAL).contains("vetoed"));
}

#[test]
fn provider_takes_the_first_model_in_the_setting_order_that_can_run_the_call() {
    let mut s = out();
    let mut unconnected = other("gemini:a");
    unconnected.connected = false;
    let mut limited = other("xai:b");
    limited.limited = true;
    let mut vetoed = other("openrouter:c");
    vetoed.vetoed = true;
    s.others = vec![
        unconnected,
        limited,
        vetoed,
        other("openai:d"),
        other("openai:e"),
    ];
    assert_eq!(route(&[PROVIDER], &s).pick, moved(PROVIDER, "openai:d"));
}

#[test]
fn a_call_with_tools_only_goes_to_a_model_with_tools() {
    let mut s = out();
    let mut text_only = other("openai:text");
    text_only.tools = false;
    s.others = vec![text_only.clone()];
    let r = route(&[PROVIDER], &s);
    assert!(matches!(r.pick, Pick::Wait { .. }));
    assert_eq!(skipped_for(&r, PROVIDER), "no other provider runs tools");
    // A call that needs only text takes it.
    s.needs_tools = false;
    assert_eq!(route(&[PROVIDER], &s).pick, moved(PROVIDER, "openai:text"));
}

#[test]
fn provider_says_why_it_was_skipped() {
    let mut s = out();
    assert!(skipped_for(&route(&[PROVIDER], &s), PROVIDER).contains("usage.other_models"));

    let mut unconnected = other("openai:a");
    unconnected.connected = false;
    s.others = vec![unconnected];
    assert!(
        skipped_for(&route(&[PROVIDER], &s), PROVIDER).contains("no other provider is connected")
    );

    let mut limited = other("openai:a");
    limited.limited = true;
    s.others = vec![limited];
    assert!(skipped_for(&route(&[PROVIDER], &s), PROVIDER).contains("out of usage too"));

    let mut vetoed = other("openai:a");
    vetoed.vetoed = true;
    s.others = vec![vetoed];
    assert!(skipped_for(&route(&[PROVIDER], &s), PROVIDER).contains("vetoed"));
}

#[test]
fn a_paid_model_the_money_rules_refuse_is_passed_over_but_a_free_one_with_a_refusal_is_not() {
    let mut s = out();
    let mut paid = other("openai:paid");
    paid.paid_by_use = true;
    paid.money_refuses = Some("the month's cap is spent".to_owned());
    s.others = vec![paid.clone()];
    let r = route(&[PROVIDER], &s);
    assert_eq!(skipped_for(&r, PROVIDER), "the month's cap is spent");

    s.others = vec![paid.clone(), other("openai:free")];
    assert_eq!(route(&[PROVIDER], &s).pick, moved(PROVIDER, "openai:free"));

    paid.money_refuses = None;
    s.others = vec![paid];
    assert_eq!(route(&[PROVIDER], &s).pick, moved(PROVIDER, "openai:paid"));

    let mut free = other("openai:free");
    free.money_refuses = Some("not about this model".to_owned());
    s.others = vec![free];
    assert_eq!(route(&[PROVIDER], &s).pick, moved(PROVIDER, "openai:free"));
}

#[test]
fn extra_usage_never_starts_with_a_cap_of_zero() {
    let mut s = armed(5.0);
    s.extra.cap_usd = 0.0;
    let r = route(&[EXTRA], &s);
    assert!(matches!(r.pick, Pick::Wait { .. }));
    assert!(skipped_for(&r, EXTRA).contains("cap is 0"));
}

#[test]
fn extra_usage_is_a_hard_limit_when_the_account_cannot_charge_it() {
    let mut s = armed(5.0);
    s.extra.account_overage = false;
    let r = route(&[EXTRA], &s);
    assert!(matches!(r.pick, Pick::Wait { .. }));
    assert!(skipped_for(&r, EXTRA).contains("account cannot charge"));
}

#[test]
fn extra_usage_does_not_cross_a_limit_it_cannot_cross() {
    let mut s = armed(5.0);
    s.out.as_mut().unwrap().overage_possible = false;
    let r = route(&[EXTRA], &s);
    assert!(matches!(r.pick, Pick::Wait { .. }));
    assert!(skipped_for(&r, EXTRA).contains("cannot cross"));
}

#[test]
fn a_cap_the_owner_set_skips_extra_usage_before_anything_is_asked() {
    // Never asked, armed, or with no extra cap at all: under a cap, extra usage is skipped for the cap itself.
    let mut never = out();
    let mut no_cap = out();
    no_cap.extra.cap_usd = 0.0;
    let mut armed = armed(5.0);
    for s in [&mut never, &mut no_cap, &mut armed] {
        let o = s.out.as_mut().unwrap();
        o.why = Cause::Cap;
        o.overage_possible = false;
        let r = route(&[EXTRA, LOCAL], s);
        assert!(matches!(r.pick, Pick::Wait { .. }), "{r:?}");
        assert!(
            skipped_for(&r, EXTRA).contains("cap the owner set"),
            "{r:?}"
        );
    }
}

#[test]
fn extra_usage_the_money_rules_refuse_is_skipped_with_their_reason() {
    let mut s = armed(5.0);
    s.extra.money_refuses = Some("the project's budget is spent".to_owned());
    assert_eq!(
        skipped_for(&route(&[EXTRA], &s), EXTRA),
        "the project's budget is spent"
    );
}

#[test]
fn the_owner_is_asked_for_two_yeses_before_extra_usage_is_spent() {
    let mut s = out();
    assert_eq!(route(&[EXTRA], &s).pick, Pick::AskExtra);
    s.extra.grant = Grant::Asked;
    assert_eq!(route(&[EXTRA], &s).pick, Pick::AwaitExtra);
    s.extra.grant = Grant::FirstYes;
    assert_eq!(route(&[EXTRA], &s).pick, Pick::AwaitExtra);
    s.extra.grant = Grant::Armed { left_usd: 4.5 };
    assert_eq!(route(&[EXTRA], &s).pick, Pick::Extra { left_usd: 4.5 });
}

#[test]
fn an_owner_who_took_extra_usage_back_is_not_asked_again() {
    let mut s = out();
    s.extra.grant = Grant::Revoked;
    let r = route(&[EXTRA, WAIT], &s);
    assert!(matches!(r.pick, Pick::Wait { .. }));
    assert!(skipped_for(&r, EXTRA).contains("took extra usage back"));
}

#[test]
fn nobody_is_asked_for_a_cap_that_cannot_cover_one_call() {
    let mut s = out();
    s.extra.cap_usd = 0.5;
    s.extra.reservation_usd = 1.0;
    let r = route(&[EXTRA], &s);
    assert!(matches!(r.pick, Pick::Wait { .. }));
    assert!(skipped_for(&r, EXTRA).contains("does not cover one call"));
}

#[test]
fn extra_usage_stops_when_what_is_left_cannot_cover_one_call() {
    let s = armed(0.99);
    let r = route(&[EXTRA], &s);
    assert!(skipped_for(&r, EXTRA).contains("spent"));
    assert_eq!(
        route(&[EXTRA], &armed(1.0)).pick,
        Pick::Extra { left_usd: 1.0 }
    );
}

#[test]
fn a_cap_lowered_below_what_was_armed_binds_at_once() {
    let mut s = armed(8.0);
    s.extra.cap_usd = 3.0;
    assert_eq!(route(&[EXTRA], &s).pick, Pick::Extra { left_usd: 3.0 });
    s.extra.cap_usd = 1.0;
    assert_eq!(route(&[EXTRA], &s).pick, Pick::Extra { left_usd: 1.0 });
    // Raised again, what was left is the most it gives.
    s.extra.cap_usd = 20.0;
    assert_eq!(route(&[EXTRA], &s).pick, Pick::Extra { left_usd: 8.0 });
}

#[test]
fn only_one_call_runs_on_extra_usage_at_a_time() {
    let mut s = armed(5.0);
    s.extra.extra_call_running = true;
    let r = route(&[EXTRA], &s);
    assert!(skipped_for(&r, EXTRA).contains("already running"));
}

#[test]
fn a_call_waiting_on_the_owner_does_not_fall_to_the_ways_after_extra() {
    let mut s = out();
    s.locals = vec![local_model("ollama:a", true, 3)];
    assert_eq!(route(&[EXTRA, LOCAL, WAIT], &s).pick, Pick::AskExtra);
    // Skipped extra hands over to the next way.
    s.extra.cap_usd = 0.0;
    let r = route(&[EXTRA, LOCAL, WAIT], &s);
    assert_eq!(r.pick, moved(LOCAL, "ollama:a"));
    assert_eq!(r.skipped.len(), 1);
}

#[test]
fn the_default_order_goes_to_another_provider_then_local_then_waits() {
    let ways = [PROVIDER, LOCAL, WAIT];
    let mut s = out();
    s.locals = vec![local_model("ollama:a", true, 3)];
    s.others = vec![other("openai:a")];
    assert_eq!(route(&ways, &s).pick, moved(PROVIDER, "openai:a"));
    s.others[0].tools = false;
    let r = route(&ways, &s);
    assert_eq!(r.pick, moved(LOCAL, "ollama:a"));
    assert_eq!(skipped_for(&r, PROVIDER), "no other provider runs tools");
    s.locals.clear();
    assert_eq!(route(&ways, &s).pick, Pick::Wait { until: Some(5000) });
}
