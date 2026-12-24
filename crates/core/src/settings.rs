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
        key: "tools.architect_may_choose",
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
    Known {
        key: "lead.model",
        default: || json!("sonnet"),
        valid: |v| providers::valid_for(v, Needs::Tools),
    },
    Known {
        key: "lead.effort",
        default: || json!("auto"),
        valid: effort,
    },
    Known {
        // Rumbo, the head of Project direction: classifies each request and convenes the departments.
        key: "direction.model",
        default: || json!("fable"),
        valid: |v| v.as_str().is_some_and(|s| !s.trim().is_empty()),
    },
    Known {
        key: "direction.effort",
        default: || json!("high"),
        valid: effort,
    },
    Known {
        // The department heads Rumbo asks in council.
        key: "head.model",
        default: || json!("fable"),
        valid: |v| v.as_str().is_some_and(|s| !s.trim().is_empty()),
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
        default: || json!("auto"),
        valid: effort,
    },
    Known {
        // The architect plans every task that is not small before a builder starts it.
        key: "architect.enabled",
        default: || json!(true),
        valid: Value::is_boolean,
    },
    Known {
        key: "architect.model",
        default: || json!("sonnet"),
        valid: |v| providers::valid_for(v, Needs::Tools),
    },
    Known {
        key: "architect.effort",
        default: || json!("auto"),
        valid: effort,
    },
    Known {
        // The product head checks every task that is not small, and every product task, against the owner's
        // request and the project's feature list before the architect plans it, while Product is on.
        key: "product_head.model",
        default: || json!("sonnet"),
        valid: |v| providers::valid_for(v, Needs::Tools),
    },
    Known {
        key: "product_head.effort",
        default: || json!("auto"),
        valid: effort,
    },
    Known {
        // The briefer turns the objective and the plan into the builder's brief, for tasks that are not small.
        key: "briefer.enabled",
        default: || json!(true),
        valid: Value::is_boolean,
    },
    Known {
        // The briefer and the coach work from their prompt alone, so any provider's model will do.
        key: "briefer.model",
        default: || json!("sonnet"),
        valid: |v| providers::valid_for(v, Needs::Text),
    },
    Known {
        key: "briefer.effort",
        default: || json!("auto"),
        valid: effort,
    },
    Known {
        key: "builder.model",
        default: || json!("sonnet"),
        valid: |v| providers::valid_for(v, Needs::Tools),
    },
    Known {
        key: "builder.effort",
        default: || json!("auto"),
        valid: effort,
    },
    Known {
        key: "reviewer.model",
        default: || json!("sonnet"),
        valid: |v| providers::valid_for(v, Needs::Tools),
    },
    Known {
        key: "reviewer.effort",
        default: || json!("auto"),
        valid: effort,
    },
    Known {
        // The final reviewer looks at the whole change once more before it is committed (tasks that are not
        // small), while Quality is on.
        key: "final_reviewer.model",
        default: || json!("sonnet"),
        valid: |v| providers::valid_for(v, Needs::Tools),
    },
    Known {
        key: "final_reviewer.effort",
        default: || json!("auto"),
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
        default: || json!("auto"),
        valid: effort,
    },
    Known {
        // What the agents may spend in a window, in US dollars of the calls' cost: the base the usage caps are a
        // percentage of. 0 = not measured, so only a cap of 0 % stops anything.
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
        // worktree gets too: copied read-only so a builder can read them but never change the real ones.
        key: "worktree.links",
        default: || json!([]),
        valid: string_list,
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
    fn efforts_are_the_cli_levels_or_auto() {
        let k = known("builder.effort").expect("known key");
        assert_eq!((k.default)(), json!("auto"));
        assert!((k.valid)(&json!("xhigh")));
        assert!(!(k.valid)(&json!("extreme")));
        assert_eq!(effort_flag(&json!("auto")), "");
        assert_eq!(effort_flag(&json!("max")), "max");
        assert_eq!(effort_flag(&json!(3)), "");
    }

    #[test]
    fn model_settings_take_refs_from_the_registry() {
        let builder = known("builder.model").expect("known key");
        for ok in ["sonnet", "claude-opus-4-1", "ollama:qwen3.8:27b"] {
            assert!((builder.valid)(&json!(ok)), "{ok}");
        }
        for bad in ["ollama:unknown", "qwen3.8:27b", "openai:gpt-5", "", " "] {
            assert!(!(builder.valid)(&json!(bad)), "{bad}");
        }
        let coach = known("coach.model").expect("known key");
        assert!((coach.valid)(&json!("openai:gpt-5")));
        assert!((coach.valid)(&json!(
            "ollama:huihui_ai/qwen3.8-abliterated:27b"
        )));
        assert!((known("briefer.model").unwrap().valid)(&json!(
            "gemini:gemini-2.5-flash"
        )));
        assert!(!(known("lead.model").unwrap().valid)(&json!("xai:grok-4")));
        // A stored value the registry refuses falls back to the default.
        let global = vec![("builder.model".to_owned(), json!("openai:gpt-5"))];
        let all = effective(&global, &[]);
        let e = get(&all, "builder.model");
        assert_eq!((&e.value, e.source), (&json!("sonnet"), Source::Default));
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
}
