//! Settings by layer: the product default, the user's global value, and a project's own value, the most specific
//! winning. Only known keys are accepted, each with a check of its value.

use serde::Serialize;
use serde_json::{Value, json};

use crate::providers::{self, Needs};

/// A setting Murmuria knows: its key, its product default, and what a valid value looks like.
pub struct Known {
    pub key: &'static str,
    pub default: fn() -> Value,
    pub valid: fn(&Value) -> bool,
}

fn string_list(v: &Value) -> bool {
    v.as_array().is_some_and(|a| {
        !a.is_empty()
            && a.iter()
                .all(|x| x.as_str().is_some_and(|s| !s.trim().is_empty()))
    })
}

fn money(v: &Value) -> bool {
    v.as_f64().is_some_and(|n| n.is_finite() && n >= 0.0)
}

fn one_of(v: &Value, options: &[&str]) -> bool {
    v.as_str().is_some_and(|s| options.contains(&s))
}

/// How hard a role's model thinks: "auto" leaves it to the CLI, the rest are its `--effort` levels.
pub const EFFORTS: &[&str] = &["auto", "low", "medium", "high", "xhigh", "max"];

fn effort(v: &Value) -> bool {
    one_of(v, EFFORTS)
}

/// The `--effort` value for a setting: empty for "auto" (the CLI decides) or anything unknown.
pub fn effort_flag(v: &Value) -> String {
    match v.as_str() {
        Some(e) if e != "auto" && EFFORTS.contains(&e) => e.to_owned(),
        _ => String::new(),
    }
}

/// The roles that may follow `usage.when_out` for their own calls, as the setting spells them.
pub const OUTAGE_ROLES: &[&str] = &[
    "starling",
    "head",
    "direction",
    "lead",
    "specialist",
    "visto",
    "coach",
    "writer",
    "improver",
    "vigia",
    "integrator",
];

/// A list of strings that all pass `known` and never repeat.
fn distinct_strings(v: &Value, known: impl Fn(&str) -> bool) -> Option<Vec<&str>> {
    let names: Vec<&str> = v
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<_>>()?;
    let distinct = names
        .iter()
        .enumerate()
        .all(|(i, n)| known(n) && !names[..i].contains(n));
    distinct.then_some(names)
}

/// What to do when usage runs out, in order: not empty, each way known and named once.
fn when_out(v: &Value) -> bool {
    distinct_strings(v, |w| crate::outage::Way::parse(w).is_some()).is_some_and(|l| !l.is_empty())
}

/// The roles that follow the plan: any of the known ones, each once; none is allowed.
fn when_out_roles(v: &Value) -> bool {
    distinct_strings(v, |r| OUTAGE_ROLES.contains(&r)).is_some()
}

/// `auto` or a model of Ollama in the catalog.
fn local_model(v: &Value) -> bool {
    v.as_str() == Some("auto")
        || v.as_str()
            .and_then(providers::resolve)
            .is_some_and(|(p, m)| p.kind == providers::ProviderKind::Ollama && m.is_some())
}

/// Models of providers that are neither Claude nor local, each once.
fn other_models(v: &Value) -> bool {
    distinct_strings(v, |r| {
        providers::resolve(r).is_some_and(|(p, m)| {
            m.is_some() && p.id != "claude" && p.location != providers::Location::Local
        })
    })
    .is_some()
}

/// A folder inside the project: relative, never climbing out of it, with no drive.
pub fn relative_dir(dir: &str) -> bool {
    let d = dir.trim();
    !d.starts_with(['/', '\\'])
        && !d.contains(':')
        && !d.split(['/', '\\']).any(|part| part == "..")
}

/// The project's checks before a task reaches the base branch: each a command (split at spaces, no shell) run in a
/// folder of the worktree.
fn checks(v: &Value) -> bool {
    v.as_array().is_some_and(|a| {
        a.iter().all(|c| {
            c.get("run")
                .and_then(Value::as_str)
                .is_some_and(|r| !r.trim().is_empty())
                && match c.get("dir") {
                    None | Some(Value::Null) => true,
                    Some(d) => d.as_str().is_some_and(relative_dir),
                }
        })
    })
}

/// The owner's vetoes: objects with a `kind` (path, package, text, work or model), a non-empty `value` and an
/// optional `note`.
fn vetoes(v: &Value) -> bool {
    v.as_array().is_some_and(|a| {
        a.iter().all(|e| {
            one_of(&e["kind"], &["path", "package", "text", "work", "model"])
                && e["value"].as_str().is_some_and(|s| !s.trim().is_empty())
                && e.get("note").is_none_or(Value::is_string)
        })
    })
}

/// A skin's id: short, lower case, nothing that could close a style sheet or a selector.
fn skin_id(s: &str) -> bool {
    (1..=40).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The owner's skins: an id and a name each, and every colour a plain `#rrggbb`, since they end up in a style sheet.
fn skins(v: &Value) -> bool {
    const COLOURS: &[&str] = &["light", "dark", "live", "sky", "hills", "sun"];
    fn colours(v: &Value) -> bool {
        match v {
            Value::String(s) => {
                s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
            }
            Value::Array(a) => !a.is_empty() && a.iter().all(colours),
            Value::Object(o) => !o.is_empty() && o.values().all(colours),
            _ => false,
        }
    }
    v.as_array().is_some_and(|a| {
        a.len() <= 50
            && a.iter().all(|s| {
                s["id"].as_str().is_some_and(skin_id)
                    && s["name"]
                        .as_str()
                        .is_some_and(|n| (1..=40).contains(&n.trim().chars().count()))
                    && one_of(&s["landscape"], &["peaks", "hills", "forest"])
                    && COLOURS.iter().all(|k| colours(&s[*k]))
            })
    })
}

/// A branch name with no spaces (so no argument can be split in two by it).
fn branch_name(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        !s.trim().is_empty()
            && !s.contains(char::is_whitespace)
            && !s.starts_with('-')
            && !s.contains("..")
    })
}

/// The licences Vigía lets a new dependency have: permissive ones (SPDX identifiers).
pub const PERMISSIVE_LICENCES: &[&str] = &[
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "0BSD",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "MPL-2.0",
    "CC0-1.0",
    "Unlicense",
    "BSL-1.0",
];

/// The characters of a head's order past which Cifra warns that it passed a starling more context than it needs.
const CONTEXT_WARN_CHARS: i64 = 12_000;
const CONTEXT_WARN_KEY: &str = "analytics.context_warn_chars";

fn positive_whole(v: &Value) -> bool {
    v.as_i64().is_some_and(|n| n > 0)
}

/// `analytics.context_warn_chars` from a project's effective settings: the one place that reads it.
pub fn context_warn_chars(all: &[Effective]) -> i64 {
    all.iter()
        .find(|e| e.key == CONTEXT_WARN_KEY)
        .filter(|e| positive_whole(&e.value))
        .and_then(|e| e.value.as_i64())
        .unwrap_or(CONTEXT_WARN_CHARS)
}

/// Every setting, in the order the interface shows them (record 0007 for the tools).
pub const KNOWN: &[Known] = &[
    Known {
        key: "tools.script_languages",
        // Crystal first; "stack" stands for the project's own languages.
        default: || json!(["crystal", "stack", "python", "go"]),
        valid: string_list,
    },
    Known {
        key: "tools.prefer_installed",
        default: || json!(true),
        valid: Value::is_boolean,
    },
    Known {
        key: "tools.installs",
        default: || json!("ask"),
        valid: |v| one_of(v, &["ask", "allowed", "never"]),
    },
    Known {
        // Whether the heads' work orders may use tools outside the owner's list.
        key: "tools.heads_may_choose",
        default: || json!(false),
        valid: Value::is_boolean,
    },
    Known {
        // The panel's look: "system" follows the operating system, or always "light" or "dark".
        key: "ui.theme",
        default: || json!("system"),
        valid: |v| one_of(v, &["system", "light", "dark"]),
    },
    Known {
        // The panel's skin, by id: its colours and the landscape of Today. A project may have its own.
        key: "ui.skin",
        default: || json!("plumage"),
        valid: |v| v.as_str().is_some_and(skin_id),
    },
    Known {
        // The owner's own skins; the built-in ones live in the panel.
        key: "ui.skins",
        default: || json!([]),
        valid: skins,
    },
    Known {
        // The panel's language choice, kept here so the guardian's tray menu follows it.
        key: "ui.language",
        default: || json!("system"),
        valid: |v| one_of(v, &["system", "es", "en"]),
    },
    Known {
        // How a project runs: "auto" (autopilot: the lead and the department heads decide what they can, the team
        // builds it and the owner hears afterwards) or "manual" (every new task waits for the owner's go-ahead and
        // every choice is the owner's).
        key: "project.mode",
        default: || json!("auto"),
        valid: |v| matches!(v.as_str(), Some("auto" | "manual")),
    },
    // Prototype: features to see and use soon, reviewed once each. Product: every order with the whole care.
    Known {
        key: crate::phase::KEY,
        default: || json!("product"),
        valid: |v| one_of(v, crate::phase::PHASES),
    },
    Known {
        key: "lead.model",
        default: || json!("opus"),
        valid: |v| providers::valid_for(v, Needs::Tools),
    },
    Known {
        key: "lead.effort",
        default: || json!("medium"),
        valid: effort,
    },
    Known {
        // Rumbo, the head of Project direction: classifies each request and convenes the departments.
        key: "direction.model",
        default: || json!("opus"),
        valid: |v| v.as_str().is_some_and(|s| !s.trim().is_empty()),
    },
    Known {
        key: "direction.effort",
        default: || json!("high"),
        valid: effort,
    },
    Known {
        // The department heads: in Rumbo's council, when they write the work orders of their piece and when they
        // review what their starlings delivered. They read the project, so only a model with tools will do.
        key: "head.model",
        default: || json!("opus"),
        valid: |v| providers::valid_for(v, Needs::Tools),
    },
    Known {
        key: "head.effort",
        default: || json!("high"),
        valid: effort,
    },
    Known {
        // The specialists Rumbo consults while he plans.
        key: "specialist.model",
        default: || json!("sonnet"),
        valid: |v| v.as_str().is_some_and(|s| !s.trim().is_empty()),
    },
    Known {
        key: "specialist.effort",
        default: || json!("medium"),
        valid: effort,
    },
    Known {
        // The starlings that work the heads' work orders: what a head is shown as the default, and what the order
        // Murmuria writes itself (when a head gives none it can use) runs on.
        key: "starling.model",
        default: || json!("sonnet"),
        valid: |v| providers::valid_for(v, Needs::Tools),
    },
    Known {
        key: "starling.effort",
        default: || json!("high"),
        valid: effort,
    },
    Known {
        // Visto, Quality's review: fresh eyes through its lenses after the head approves an order that is not
        // small, while Quality is on.
        key: "visto.model",
        default: || json!("opus"),
        valid: |v| providers::valid_for(v, Needs::Tools),
    },
    Known {
        key: "visto.effort",
        default: || json!("high"),
        valid: effort,
    },
    Known {
        // The coach keeps short lessons from finished tasks, which the next agents of the project read, while
        // Continuous improvement is on.
        key: "coach.model",
        default: || json!("sonnet"),
        valid: |v| providers::valid_for(v, Needs::Text),
    },
    Known {
        key: "coach.effort",
        default: || json!("medium"),
        valid: effort,
    },
    Known {
        // Communication's writer puts each piece in the owner's words (`crate::writer`).
        key: "writer.model",
        default: || json!("sonnet"),
        valid: |v| providers::valid_for(v, Needs::Text),
    },
    Known {
        key: "writer.effort",
        default: || json!("low"),
        valid: effort,
    },
    Known {
        // The starling that looks at how the last features went and proposes changes (`crate::improve`).
        key: "improver.model",
        default: || json!("opus"),
        valid: |v| providers::valid_for(v, Needs::Text),
    },
    Known {
        key: "improver.effort",
        default: || json!("medium"),
        valid: effort,
    },
    Known {
        // The most that may really be charged in a calendar month, in US dollars, by whatever is paid by use
        // (`crate::money`). 0 = nothing may.
        key: crate::money::CAP_KEY,
        default: || json!(0),
        valid: money,
    },
    Known {
        // What the calls of a window may cost, estimated in US dollars: what the usage caps are a percentage of until
        // the provider says how much of the plan is used. 0 = not measured, so only a cap of 0 % stops anything then.
        key: "usage.five_hour_budget_usd",
        default: || json!(0),
        valid: money,
    },
    Known {
        key: "usage.weekly_budget_usd",
        default: || json!(0),
        valid: money,
    },
    Known {
        // Untracked paths of the project folder (private notes, local agent instructions) that every task's
        // worktree gets too: copied read-only so a starling can read them but never change the real ones.
        key: "worktree.links",
        default: || json!([]),
        valid: string_list,
    },
    Known {
        // Integration: a task that passed review is rebased on the base branch, checked and moved onto it. Off, the
        // branch is left as it is, as before.
        key: "integration.enabled",
        default: || json!(true),
        valid: Value::is_boolean,
    },
    Known {
        // The branch tasks start from and are integrated into.
        key: "integration.base",
        default: || json!("main"),
        valid: branch_name,
    },
    Known {
        // Publishing is the owner's choice per project: with it on, the base branch (and the linked repositories
        // that have an upstream) are pushed after Vigía has looked at what goes out.
        key: "integration.push",
        default: || json!(false),
        valid: Value::is_boolean,
    },
    Known {
        key: "integration.remote",
        default: || json!("origin"),
        valid: branch_name,
    },
    Known {
        // The project's own checks, run in the integrated worktree before the base branch moves:
        // `[{"dir": "ui/apps/panel", "run": "pnpm exec vitest run"}]`. Empty runs none.
        key: "integration.checks",
        default: || json!([]),
        valid: checks,
    },
    Known {
        // Resolves a conflict between a task and the base branch, with write tools inside the task's worktree.
        key: "integrator.model",
        default: || json!("opus"),
        valid: |v| providers::valid_for(v, Needs::Tools),
    },
    Known {
        key: "integrator.effort",
        default: || json!("high"),
        valid: effort,
    },
    Known {
        // Models the owner's plan does not include (they ask for paid extra usage): heads are never offered them.
        key: "models.outside_plan",
        default: || json!(["fable"]),
        valid: |v| {
            v.as_array()
                .is_some_and(|a| a.iter().all(|m| providers::valid_for(m, Needs::Text)))
        },
    },
    Known {
        // What happens to a part a restricted model refused. `reroute`: it goes to the best unrestricted model that
        // accepts it. `ask`: the owner is asked for each refused part. `never`: a refusal is retried and then blocks.
        key: "models.refusals",
        default: || json!("reroute"),
        valid: |v| one_of(v, &["reroute", "ask", "never"]),
    },
    Known {
        // What a call does when its model's usage runs out, in order, the first that applies winning: `wait` for the
        // renewal, `local` (a local model), `provider` (another provider's model) or `extra` (paid extra usage, only
        // under `usage.extra_cap_usd` and the owner's two yeses). Waiting when nothing else applies is implicit.
        key: "usage.when_out",
        default: || json!(["provider", "local", "wait"]),
        valid: when_out,
    },
    Known {
        // The roles that follow `usage.when_out` for their own calls; every other role waits for the renewal.
        key: "usage.when_out_roles",
        default: || json!(["starling"]),
        valid: when_out_roles,
    },
    Known {
        // The local model the `local` way moves a call to: "auto" picks the most capable one that is ready.
        key: "usage.local_model",
        default: || json!("auto"),
        valid: local_model,
    },
    Known {
        // The models of other providers the `provider` way tries, in order.
        key: "usage.other_models",
        default: || json!([]),
        valid: other_models,
    },
    Known {
        // The most extra usage may cost, in US dollars. 0 means it never starts.
        key: "usage.extra_cap_usd",
        default: || json!(0),
        valid: money,
    },
    Known {
        // The folder the agents' builds go in, on the disk with the most room, say. Empty is Murmuria's data folder.
        key: crate::builds::KEY,
        default: || json!(""),
        valid: crate::builds::valid,
    },
    Known {
        // The licences a new dependency may have before a task is integrated; any other, or none, stops it.
        key: "vigia.licences",
        default: || json!(PERMISSIVE_LICENCES),
        valid: string_list,
    },
    Known {
        // What the owner never allows in a change: a path, a dependency or a text, each with an optional note.
        // Vigía checks them before every commit reaches the base branch and before every push. A work is kept from the
        // heads and judged before it starts; a model is left out of what a head may pick, replaced when one picks it
        // and refused by every agent call.
        key: "vigia.vetoes",
        default: || json!([]),
        valid: vetoes,
    },
    Known {
        // Vigía's veto judge: reads a request or an order and says whether it asks for work the owner vetoed. It
        // works from the text it is given, so any model will do.
        key: "vigia.model",
        default: || json!("sonnet"),
        valid: |v| providers::valid_for(v, Needs::Text),
    },
    Known {
        key: "vigia.effort",
        default: || json!("medium"),
        valid: effort,
    },
    Known {
        // Cifra warns the head, the card and the chat when the part of a starling's message the head chose passes this.
        key: CONTEXT_WARN_KEY,
        default: || json!(CONTEXT_WARN_CHARS),
        valid: positive_whole,
    },
];

pub fn known(key: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.key == key)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Default,
    Global,
    Project,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Effective {
    pub key: &'static str,
    pub value: Value,
    pub source: Source,
    /// The value the project would get without its own: what "use global" goes back to.
    pub inherited: Value,
}

/// The effective value of every known setting, from the stored global and project values.
pub fn effective(global: &[(String, Value)], project: &[(String, Value)]) -> Vec<Effective> {
    let find = |rows: &[(String, Value)], key: &str| {
        rows.iter()
            .find(|(k, v)| k == key && known(key).is_some_and(|kn| (kn.valid)(v)))
            .map(|(_, v)| v.clone())
    };
    KNOWN
        .iter()
        .map(|k| {
            let g = find(global, k.key);
            let inherited = g.clone().unwrap_or_else(k.default);
            match (find(project, k.key), g) {
                (Some(v), _) => Effective {
                    key: k.key,
                    value: v,
                    source: Source::Project,
                    inherited,
                },
                (None, Some(v)) => Effective {
                    key: k.key,
                    value: v,
                    source: Source::Global,
                    inherited,
                },
                (None, None) => Effective {
                    key: k.key,
                    value: (k.default)(),
                    source: Source::Default,
                    inherited,
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get<'a>(all: &'a [Effective], key: &str) -> &'a Effective {
        all.iter().find(|e| e.key == key).expect("known key")
    }

    #[test]
    fn the_context_warning_threshold_is_a_positive_whole_number() {
        let k = known(CONTEXT_WARN_KEY).expect("known key");
        assert_eq!((k.default)(), json!(12_000));
        assert!((k.valid)(&json!(500)));
        assert!(!(k.valid)(&json!(0)));
        assert!(!(k.valid)(&json!(-3)));
        assert!(!(k.valid)(&json!("big")));
        assert_eq!(context_warn_chars(&effective(&[], &[])), 12_000);
        let own = [(CONTEXT_WARN_KEY.to_owned(), json!(800))];
        assert_eq!(context_warn_chars(&effective(&[], &own)), 800);
        let bad = [(CONTEXT_WARN_KEY.to_owned(), json!(-1))];
        assert_eq!(context_warn_chars(&effective(&bad, &[])), 12_000);
    }

    #[test]
    fn efforts_are_the_cli_levels_or_auto() {
        let k = known("starling.effort").expect("known key");
        assert_eq!((k.default)(), json!("high"));
        assert!((k.valid)(&json!("xhigh")));
        assert!(!(k.valid)(&json!("extreme")));
        assert_eq!(effort_flag(&json!("auto")), "");
        assert_eq!(effort_flag(&json!("max")), "max");
        assert_eq!(effort_flag(&json!(3)), "");
    }

    #[test]
    fn model_settings_take_refs_from_the_registry() {
        let starling = known("starling.model").expect("known key");
        for ok in ["sonnet", "claude-opus-4-1", "ollama:qwen3.8:27b"] {
            assert!((starling.valid)(&json!(ok)), "{ok}");
        }
        for bad in ["ollama:unknown", "qwen3.8:27b", "openai:gpt-5", "", " "] {
            assert!(!(starling.valid)(&json!(bad)), "{bad}");
        }
        let coach = known("coach.model").expect("known key");
        assert!((coach.valid)(&json!("openai:gpt-5")));
        assert!((coach.valid)(&json!(
            "ollama:huihui_ai/qwen3.8-abliterated:27b"
        )));
        // Heads read the project: only models with tools.
        let head = known("head.model").unwrap();
        assert!((head.valid)(&json!("fable")) && (head.valid)(&json!("ollama:qwen3.8:27b")));
        assert!(!(head.valid)(&json!("gemini:gemini-2.5-flash")));
        // The fixed stages the heads replaced are gone, and so are their settings.
        for gone in [
            "architect.enabled",
            "architect.model",
            "briefer.enabled",
            "briefer.model",
            "product_head.model",
            "builder.model",
            "builder.effort",
            "tools.architect_may_choose",
        ] {
            assert!(known(gone).is_none(), "{gone}");
        }
        assert!(known("tools.heads_may_choose").is_some());
        assert!(!(known("lead.model").unwrap().valid)(&json!("xai:grok-4")));
        // A stored value the registry refuses falls back to the default.
        let global = vec![("starling.model".to_owned(), json!("openai:gpt-5"))];
        let all = effective(&global, &[]);
        let e = get(&all, "starling.model");
        assert_eq!((&e.value, e.source), (&json!("sonnet"), Source::Default));
    }

    #[test]
    fn integration_settings_have_safe_defaults_and_validators() {
        let all = effective(&[], &[]);
        assert_eq!(get(&all, "integration.enabled").value, json!(true));
        assert_eq!(get(&all, "integration.push").value, json!(false));
        assert_eq!(get(&all, "integration.base").value, json!("main"));
        assert_eq!(get(&all, "integration.remote").value, json!("origin"));
        assert_eq!(get(&all, "integration.checks").value, json!([]));
        assert_eq!(get(&all, "integrator.model").value, json!("opus"));
        assert_eq!(get(&all, "integrator.effort").value, json!("high"));
        let licences = get(&all, "vigia.licences").value.clone();
        assert!(licences.as_array().unwrap().contains(&json!("MIT")));
        assert!(
            !licences
                .as_array()
                .unwrap()
                .contains(&json!("GPL-3.0-only"))
        );

        let base = known("integration.base").unwrap();
        assert!((base.valid)(&json!("release")));
        for bad in ["", " ", "my branch", "-x", "a..b"] {
            assert!(!(base.valid)(&json!(bad)), "{bad:?}");
        }
        assert!(!(base.valid)(&json!(1)));
        let checks = known("integration.checks").unwrap();
        assert!((checks.valid)(&json!([])));
        assert!((checks.valid)(&json!([
            {"run": "cargo test --workspace"},
            {"dir": "ui/apps/panel", "run": "pnpm exec vitest run"},
            {"dir": "", "run": "git --version"}
        ])));
        for bad in [
            json!([{"dir": "../outside", "run": "x"}]),
            json!([{"dir": "a/../../b", "run": "x"}]),
            json!([{"dir": "ui\\..\\x", "run": "x"}]),
            json!([{"dir": "/etc", "run": "x"}]),
            json!([{"dir": "C:\\x", "run": "x"}]),
            json!([{"dir": "ui", "run": ""}]),
            json!([{"dir": "ui", "run": "  "}]),
            json!([{"dir": "ui"}]),
            json!([{"dir": 3, "run": "x"}]),
            json!(["cargo test"]),
            json!("cargo test"),
        ] {
            assert!(!(checks.valid)(&bad), "{bad}");
        }
        // The integrator writes files, so only a model that takes tools.
        let model = known("integrator.model").unwrap();
        assert!((model.valid)(&json!("sonnet")));
        assert!(!(model.valid)(&json!("openai:gpt-5")));
    }

    #[test]
    fn vetoes_are_a_list_of_kind_value_and_note() {
        let all = effective(&[], &[]);
        assert_eq!(get(&all, "vigia.vetoes").value, json!([]));
        let k = known("vigia.vetoes").unwrap();
        for ok in [
            json!([]),
            json!([{"kind": "path", "value": "secrets/**"}]),
            json!([
                {"kind": "package", "value": "left-pad", "note": "abandoned"},
                {"kind": "text", "value": "internal.example", "note": ""}
            ]),
        ] {
            assert!((k.valid)(&ok), "{ok}");
        }
        for bad in [
            json!({"kind": "path", "value": "x"}),
            json!(["path"]),
            json!([{"kind": "path"}]),
            json!([{"kind": "path", "value": ""}]),
            json!([{"kind": "path", "value": "  "}]),
            json!([{"kind": "path", "value": 3}]),
            json!([{"kind": "licence", "value": "x"}]),
            json!([{"value": "x"}]),
            json!([{"kind": "text", "value": "x", "note": 1}]),
            json!([{"kind": "text", "value": "x"}, "oops"]),
        ] {
            assert!(!(k.valid)(&bad), "{bad}");
        }
        // A stored value the check refuses falls back to the default.
        let global = vec![(
            "vigia.vetoes".to_owned(),
            json!([{"kind": "x", "value": "y"}]),
        )];
        assert_eq!(
            get(&effective(&global, &[]), "vigia.vetoes").source,
            Source::Default
        );
    }

    #[test]
    fn vetoes_also_take_work_and_models() {
        let k = known("vigia.vetoes").unwrap();
        assert!((k.valid)(&json!([
            {"kind": "work", "value": "scraping a site that forbids it", "note": "terms"},
            {"kind": "model", "value": "ollama:qwen3.8:27b"}
        ])));
        assert!(!(k.valid)(&json!([{"kind": "model", "value": " "}])));
    }

    #[test]
    fn refusals_are_rerouted_asked_about_or_never_moved() {
        let k = known("models.refusals").unwrap();
        assert_eq!((k.default)(), json!("reroute"));
        for ok in ["reroute", "ask", "never"] {
            assert!((k.valid)(&json!(ok)), "{ok}");
        }
        for bad in ["always", "", "Reroute"] {
            assert!(!(k.valid)(&json!(bad)), "{bad}");
        }
        assert!(!(k.valid)(&json!(true)));
        let global = vec![("models.refusals".to_owned(), json!("ask"))];
        let project = vec![("models.refusals".to_owned(), json!("never"))];
        let all = effective(&global, &project);
        let e = get(&all, "models.refusals");
        assert_eq!((&e.value, e.source), (&json!("never"), Source::Project));
        assert_eq!(e.inherited, json!("ask"));
    }

    #[test]
    fn running_out_of_usage_defaults_to_another_provider_then_local_then_waiting_without_money() {
        let all = effective(&[], &[]);
        assert_eq!(
            get(&all, "usage.when_out").value,
            json!(["provider", "local", "wait"])
        );
        assert_eq!(get(&all, "usage.when_out_roles").value, json!(["starling"]));
        assert_eq!(get(&all, "usage.local_model").value, json!("auto"));
        assert_eq!(get(&all, "usage.other_models").value, json!([]));
        assert_eq!(get(&all, "usage.extra_cap_usd").value, json!(0));
    }

    #[test]
    fn when_out_is_a_non_empty_list_of_distinct_known_ways() {
        let k = known("usage.when_out").unwrap();
        for ok in [
            json!(["wait"]),
            json!(["extra", "local", "wait"]),
            json!(["wait", "local", "provider", "extra"]),
        ] {
            assert!((k.valid)(&ok), "{ok}");
        }
        for bad in [
            json!([]),
            json!(["local", "local"]),
            json!(["sometimes"]),
            json!(["Local"]),
            json!(["local", 3]),
            json!("local"),
            json!(null),
        ] {
            assert!(!(k.valid)(&bad), "{bad}");
        }
        let project = vec![("usage.when_out".to_owned(), json!(["wait"]))];
        let all = effective(&[], &project);
        let e = get(&all, "usage.when_out");
        assert_eq!((&e.value, e.source), (&json!(["wait"]), Source::Project));
        // A stored value that is not valid falls back to the default.
        let stored = vec![("usage.when_out".to_owned(), json!([]))];
        assert_eq!(
            get(&effective(&stored, &[]), "usage.when_out").source,
            Source::Default
        );
    }

    #[test]
    fn the_roles_that_follow_are_distinct_known_ones_and_may_be_none() {
        let k = known("usage.when_out_roles").unwrap();
        for ok in [
            json!([]),
            json!(["starling"]),
            json!(OUTAGE_ROLES),
            json!(["lead", "head"]),
        ] {
            assert!((k.valid)(&ok), "{ok}");
        }
        for bad in [
            json!(["starling", "starling"]),
            json!(["trina"]),
            json!([""]),
            json!([1]),
            json!("starling"),
        ] {
            assert!(!(k.valid)(&bad), "{bad}");
        }
        let global = vec![(
            "usage.when_out_roles".to_owned(),
            json!(["starling", "head"]),
        )];
        let project = vec![("usage.when_out_roles".to_owned(), json!([]))];
        let all = effective(&global, &project);
        let e = get(&all, "usage.when_out_roles");
        assert_eq!((&e.value, e.source), (&json!([]), Source::Project));
        assert_eq!(e.inherited, json!(["starling", "head"]));
    }

    #[test]
    fn the_local_model_is_auto_or_an_ollama_model() {
        let k = known("usage.local_model").unwrap();
        for ok in [
            "auto",
            "ollama:qwen3.8:27b",
            "ollama:huihui_ai/qwen3.8-abliterated:27b",
        ] {
            assert!((k.valid)(&json!(ok)), "{ok}");
        }
        for bad in ["sonnet", "openai:gpt-5", "ollama:unknown", "Auto", ""] {
            assert!(!(k.valid)(&json!(bad)), "{bad}");
        }
        assert!(!(k.valid)(&json!(4)));
        let project = vec![("usage.local_model".to_owned(), json!("ollama:qwen3.8:27b"))];
        let all = effective(&[], &project);
        let e = get(&all, "usage.local_model");
        assert_eq!(
            (&e.value, e.source),
            (&json!("ollama:qwen3.8:27b"), Source::Project)
        );
        assert_eq!(e.inherited, json!("auto"));
    }

    #[test]
    fn other_models_are_distinct_catalog_models_of_neither_claude_nor_a_local_provider() {
        let k = known("usage.other_models").unwrap();
        for ok in [
            json!([]),
            json!(["openai:gpt-5"]),
            json!(["gemini:gemini-2.5-flash", "openrouter:openai/gpt-5-mini"]),
        ] {
            assert!((k.valid)(&ok), "{ok}");
        }
        for bad in [
            json!(["openai:gpt-5", "openai:gpt-5"]),
            json!(["sonnet"]),
            json!(["claude-opus-4-1"]),
            json!(["claude:sonnet"]),
            json!(["ollama:qwen3.8:27b"]),
            json!(["openai:unknown"]),
            json!(["nobody:model"]),
            json!([""]),
            json!([1]),
            json!("openai:gpt-5"),
        ] {
            assert!(!(k.valid)(&bad), "{bad}");
        }
        let global = vec![("usage.other_models".to_owned(), json!(["openai:gpt-5"]))];
        let project = vec![("usage.other_models".to_owned(), json!(["xai:grok-4"]))];
        let all = effective(&global, &project);
        let e = get(&all, "usage.other_models");
        assert_eq!(
            (&e.value, e.source),
            (&json!(["xai:grok-4"]), Source::Project)
        );
        assert_eq!(e.inherited, json!(["openai:gpt-5"]));
    }

    #[test]
    fn the_extra_usage_cap_is_money_and_zero_by_default() {
        let k = known("usage.extra_cap_usd").unwrap();
        assert_eq!((k.default)(), json!(0));
        for ok in [json!(0), json!(5), json!(12.5)] {
            assert!((k.valid)(&ok), "{ok}");
        }
        for bad in [json!(-1), json!("5"), json!(null), json!(true)] {
            assert!(!(k.valid)(&bad), "{bad}");
        }
        let global = vec![("usage.extra_cap_usd".to_owned(), json!(10))];
        let project = vec![("usage.extra_cap_usd".to_owned(), json!(3))];
        let all = effective(&global, &project);
        let e = get(&all, "usage.extra_cap_usd");
        assert_eq!((&e.value, e.source), (&json!(3), Source::Project));
        assert_eq!(e.inherited, json!(10));
    }

    #[test]
    fn the_veto_judge_defaults_to_sonnet_at_medium_effort() {
        let all = effective(&[], &[]);
        assert_eq!(get(&all, "vigia.model").value, json!("sonnet"));
        assert_eq!(get(&all, "vigia.effort").value, json!("medium"));
        let model = known("vigia.model").unwrap();
        assert!((model.valid)(&json!("openai:gpt-5")));
        assert!(!(model.valid)(&json!("")));
    }

    #[test]
    fn no_default_model_is_outside_the_default_set() {
        // Every role defaults to opus, sonnet or haiku.
        for k in KNOWN.iter().filter(|k| k.key.ends_with(".model")) {
            let v = (k.default)();
            assert!(
                matches!(v.as_str(), Some("opus" | "sonnet" | "haiku")),
                "{} defaults to {v}",
                k.key
            );
        }
    }

    #[test]
    fn the_panel_language_is_system_es_or_en() {
        let k = known("ui.language").expect("known key");
        assert_eq!((k.default)(), json!("system"));
        assert!(["system", "es", "en"].iter().all(|v| (k.valid)(&json!(v))));
        assert!(!(k.valid)(&json!("fr")));
    }

    #[test]
    fn with_nothing_stored_crystal_comes_first_and_installs_ask() {
        let all = effective(&[], &[]);
        assert_eq!(
            get(&all, "tools.script_languages").value,
            json!(["crystal", "stack", "python", "go"])
        );
        assert_eq!(get(&all, "tools.installs").value, json!("ask"));
        assert!(all.iter().all(|e| e.source == Source::Default));
    }

    #[test]
    fn a_project_value_wins_over_the_global_one_which_wins_over_the_default() {
        let global = vec![("tools.installs".to_owned(), json!("never"))];
        let project = vec![("tools.installs".to_owned(), json!("allowed"))];
        let p = effective(&global, &project);
        let e = get(&p, "tools.installs");
        assert_eq!(
            (&e.value, e.source, &e.inherited),
            (&json!("allowed"), Source::Project, &json!("never"))
        );
        let g = effective(&global, &[]);
        assert_eq!(get(&g, "tools.installs").source, Source::Global);
    }

    #[test]
    fn stored_values_that_are_not_valid_are_ignored() {
        let global = vec![
            ("tools.installs".to_owned(), json!("sometimes")),
            ("tools.script_languages".to_owned(), json!([])),
            ("unknown.key".to_owned(), json!(1)),
        ];
        let all = effective(&global, &[]);
        assert_eq!(get(&all, "tools.installs").source, Source::Default);
        assert_eq!(get(&all, "tools.script_languages").source, Source::Default);
        assert!(known("unknown.key").is_none());
    }

    #[test]
    fn a_skin_only_takes_plain_colours() {
        let check = |key: &str, v: Value| (known(key).expect("known key").valid)(&v);
        assert!(check("ui.skin", json!("plumage")) && check("ui.skin", json!("my-skin-2")));
        assert!(!check("ui.skin", json!("</style>")) && !check("ui.skin", json!("")));
        let shade = json!({"frame": "#1e1b3d", "back": "#e3e0ed"});
        let good = json!({"id": "sea", "name": "Mar", "landscape": "hills", "light": shade, "dark": shade,
                          "live": ["#111111"], "sky": ["#111111"], "hills": ["#111111"], "sun": "#ffeeaa"});
        assert!(check("ui.skins", json!([good])) && check("ui.skins", json!([])));
        for (key, bad) in [
            ("sun", json!("red;}")),
            ("light", json!({"frame": "url(x)"})),
            ("landscape", json!("sea")),
            ("id", json!("A B")),
            ("sky", json!([])),
        ] {
            let mut s = good.clone();
            s[key] = bad;
            assert!(!check("ui.skins", json!([s])), "{key}");
        }
    }
}
