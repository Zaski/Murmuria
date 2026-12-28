//! The providers and models Murmuria can run a role on, with their traits: where they run, whether they refuse some
//! work, how capable they are and what they cost. A role's `<role>.model` setting holds a model ref: a bare Claude
//! model (`sonnet`, or a full Claude id), or `<provider>:<model id>` for any other provider, split at the first colon
//! (so `ollama:huihui_ai/qwen3.8-abliterated:27b` names the provider `ollama` and that model).

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    /// On this computer: free, private, works offline.
    Local,
    Remote,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Cost {
    /// Runs on this computer.
    Free,
    /// Included in the Claude plan; the CLI still reports a cost estimate, which the usage caps count.
    Plan,
    /// Paid per token, at the provider's list price.
    Metered {
        input_usd_per_mtok: f64,
        output_usd_per_mtok: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    /// The Claude Code CLI.
    ClaudeCli,
    /// Ollama on this computer, run through the Claude Code CLI with its Anthropic Messages API.
    Ollama,
    /// A chat completions endpoint: text only, no tools.
    OpenAiCompatible {
        base_url: &'static str,
        /// Whether it takes `reasoning_effort`.
        reasoning_effort: bool,
    },
}

impl ProviderKind {
    pub fn code(&self) -> &'static str {
        match self {
            ProviderKind::ClaudeCli => "claude_cli",
            ProviderKind::Ollama => "ollama",
            ProviderKind::OpenAiCompatible { .. } => "openai_compatible",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProviderInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: ProviderKind,
    /// Whether it needs a key stored in the data folder.
    pub needs_key: bool,
    pub location: Location,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ModelInfo {
    pub provider: &'static str,
    /// The provider's own id for the model.
    pub id: &'static str,
    /// What a role's setting holds to use it.
    #[serde(rename = "ref")]
    pub model_ref: &'static str,
    pub label: &'static str,
    pub location: Location,
    /// Whether it refuses some work (most provider models do).
    pub restricted: bool,
    /// How capable it is, 1 (least) to 5 (most).
    pub tier: u8,
    pub cost: Cost,
    /// Whether it runs through the CLI with tools (read and edit files, run commands).
    pub tools: bool,
}

pub const PROVIDERS: &[ProviderInfo] = &[
    ProviderInfo {
        id: "claude",
        name: "Claude",
        kind: ProviderKind::ClaudeCli,
        needs_key: false,
        location: Location::Remote,
    },
    ProviderInfo {
        id: "ollama",
        name: "Ollama",
        kind: ProviderKind::Ollama,
        needs_key: false,
        location: Location::Local,
    },
    ProviderInfo {
        id: "openai",
        name: "OpenAI",
        kind: ProviderKind::OpenAiCompatible {
            base_url: "https://api.openai.com/v1",
            reasoning_effort: true,
        },
        needs_key: true,
        location: Location::Remote,
    },
    ProviderInfo {
        id: "gemini",
        name: "Gemini",
        kind: ProviderKind::OpenAiCompatible {
            base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
            reasoning_effort: true,
        },
        needs_key: true,
        location: Location::Remote,
    },
    ProviderInfo {
        id: "xai",
        name: "Grok",
        kind: ProviderKind::OpenAiCompatible {
            base_url: "https://api.x.ai/v1",
            reasoning_effort: false,
        },
        needs_key: true,
        location: Location::Remote,
    },
    ProviderInfo {
        id: "openrouter",
        name: "OpenRouter",
        kind: ProviderKind::OpenAiCompatible {
            base_url: "https://openrouter.ai/api/v1",
            reasoning_effort: false,
        },
        needs_key: true,
        location: Location::Remote,
    },
];

const fn claude(id: &'static str, label: &'static str, tier: u8) -> ModelInfo {
    ModelInfo {
        provider: "claude",
        id,
        model_ref: id,
        label,
        location: Location::Remote,
        restricted: true,
        tier,
        cost: Cost::Plan,
        tools: true,
    }
}

const fn metered(
    provider: &'static str,
    id: &'static str,
    model_ref: &'static str,
    label: &'static str,
    tier: u8,
    prices: (f64, f64),
) -> ModelInfo {
    ModelInfo {
        provider,
        id,
        model_ref,
        label,
        location: Location::Remote,
        restricted: true,
        tier,
        cost: Cost::Metered {
            input_usd_per_mtok: prices.0,
            output_usd_per_mtok: prices.1,
        },
        tools: false,
    }
}

/// Every model Murmuria offers, by provider. Claude also takes any full Claude model id; the other providers take
/// only these.
pub const MODELS: &[ModelInfo] = &[
    claude("fable", "Fable", 5),
    claude("opus", "Opus", 4),
    claude("sonnet", "Sonnet", 3),
    claude("haiku", "Haiku", 2),
    ModelInfo {
        provider: "ollama",
        id: "qwen3.8:27b",
        model_ref: "ollama:qwen3.8:27b",
        label: "Qwen 3.8 27B",
        location: Location::Local,
        restricted: true,
        tier: 2,
        cost: Cost::Free,
        tools: true,
    },
    ModelInfo {
        provider: "ollama",
        id: "huihui_ai/qwen3.8-abliterated:27b",
        model_ref: "ollama:huihui_ai/qwen3.8-abliterated:27b",
        label: "Qwen 3.8 27B abliterated",
        location: Location::Local,
        restricted: false,
        tier: 1,
        cost: Cost::Free,
        tools: true,
    },
    metered("openai", "gpt-5", "openai:gpt-5", "GPT-5", 4, (1.25, 10.0)),
    metered(
        "openai",
        "gpt-5-mini",
        "openai:gpt-5-mini",
        "GPT-5 mini",
        2,
        (0.25, 2.0),
    ),
    metered(
        "gemini",
        "gemini-2.5-pro",
        "gemini:gemini-2.5-pro",
        "Gemini 2.5 Pro",
        4,
        (1.25, 10.0),
    ),
    metered(
        "gemini",
        "gemini-2.5-flash",
        "gemini:gemini-2.5-flash",
        "Gemini 2.5 Flash",
        2,
        (0.30, 2.50),
    ),
    metered("xai", "grok-4", "xai:grok-4", "Grok 4", 4, (3.0, 15.0)),
    metered(
        "xai",
        "grok-3-mini",
        "xai:grok-3-mini",
        "Grok 3 mini",
        2,
        (0.30, 0.50),
    ),
    metered(
        "openrouter",
        "openai/gpt-5",
        "openrouter:openai/gpt-5",
        "GPT-5",
        4,
        (1.25, 10.0),
    ),
    metered(
        "openrouter",
        "openai/gpt-5-mini",
        "openrouter:openai/gpt-5-mini",
        "GPT-5 mini",
        2,
        (0.25, 2.0),
    ),
];

pub fn provider(id: &str) -> Option<&'static ProviderInfo> {
    PROVIDERS.iter().find(|p| p.id == id)
}

/// A provider's models in catalog order.
pub fn models_of(provider: &str) -> impl Iterator<Item = &'static ModelInfo> + '_ {
    MODELS.iter().filter(move |m| m.provider == provider)
}

/// The models that refuse nothing, most capable tier first and then in registry order; only those that run with
/// tools when `tools` is true. The caller leaves out the ones the owner vetoed.
pub fn unrestricted_models(tools: bool) -> Vec<&'static ModelInfo> {
    unrestricted_in(MODELS, tools)
}

fn unrestricted_in(models: &[ModelInfo], tools: bool) -> Vec<&ModelInfo> {
    let mut found: Vec<&ModelInfo> = models
        .iter()
        .filter(|m| !m.restricted && (m.tools || !tools))
        .collect();
    // A stable sort keeps the registry order within a tier.
    found.sort_by_key(|m| std::cmp::Reverse(m.tier));
    found
}

/// A model ref as its provider and model id: no colon is a Claude model; otherwise split at the first colon.
/// None for an empty ref, or a Claude id with spaces.
pub fn parse_ref(r: &str) -> Option<(&str, &str)> {
    let r = r.trim();
    if r.is_empty() {
        return None;
    }
    match r.split_once(':') {
        None if !r.contains(char::is_whitespace) => Some(("claude", r)),
        None => None,
        Some((p, m)) if !p.is_empty() && !m.is_empty() => Some((p, m)),
        Some(_) => None,
    }
}

/// What a ref runs on: its provider and, when the catalog has it, the model. Any Claude id is accepted (a full id
/// has no catalog entry); a model of another provider must be in the catalog.
pub fn resolve(r: &str) -> Option<(&'static ProviderInfo, Option<&'static ModelInfo>)> {
    let (p, m) = parse_ref(r)?;
    let info = provider(p)?;
    let model = models_of(info.id).find(|x| x.id == m);
    match info.kind {
        ProviderKind::ClaudeCli => Some((info, model)),
        _ => model.map(|x| (info, Some(x))),
    }
}

/// Whether a model may refuse work its maker's rules forbid. A ref the registry does not know counts as restricted.
pub fn restricted(r: &str) -> bool {
    resolve(r).is_none_or(|(_, m)| m.is_none_or(|m| m.restricted))
}

/// The provider and model id a run is recorded with: `claude` and `sonnet`, `ollama` and `qwen3.8:27b`. An unknown
/// ref keeps its text under the provider it names.
pub fn run_identity(r: &str) -> (String, String) {
    match parse_ref(r) {
        Some((p, m)) => (p.to_owned(), m.to_owned()),
        None => ("claude".to_owned(), r.to_owned()),
    }
}

/// What a role needs from its model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    /// It reads or changes the project with tools: only the CLI's models.
    Tools,
    /// It works from what its prompt carries: any model.
    Text,
}

/// The roles that work from their prompt alone: the coach, the writer and the improver. Every other role uses tools.
pub fn role_needs(role: &str) -> Needs {
    match role {
        "coach" | "improver" | crate::writer::ROLE => Needs::Text,
        _ => Needs::Tools,
    }
}

/// Whether a stored setting is a ref this role can run on.
pub fn valid_for(v: &Value, needs: Needs) -> bool {
    let Some(r) = v.as_str() else {
        return false;
    };
    match resolve(r) {
        None => false,
        Some((_, None)) => true,
        Some((_, Some(m))) => needs == Needs::Text || m.tools,
    }
}

/// The effort a call on this ref is made with: Claude takes every level; Ollama none (it is not known to work
/// through it); an OpenAI-compatible provider low, medium or high when it takes `reasoning_effort`, with xhigh and
/// max as high.
pub fn effort_for(r: &str, effort: &str) -> String {
    match resolve(r).map(|(p, _)| p.kind) {
        Some(ProviderKind::Ollama) => String::new(),
        Some(ProviderKind::OpenAiCompatible {
            reasoning_effort, ..
        }) => match effort {
            _ if !reasoning_effort => String::new(),
            "low" | "medium" | "high" => effort.to_owned(),
            "xhigh" | "max" => "high".to_owned(),
            _ => String::new(),
        },
        _ => effort.to_owned(),
    }
}

/// What a metered call cost at the model's list price; 0 for free and plan models.
pub fn metered_cost(model: &ModelInfo, tokens_in: i64, tokens_out: i64) -> f64 {
    match model.cost {
        Cost::Metered {
            input_usd_per_mtok,
            output_usd_per_mtok,
        } => {
            (tokens_in.max(0) as f64 * input_usd_per_mtok
                + tokens_out.max(0) as f64 * output_usd_per_mtok)
                / 1_000_000.0
        }
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn refs_split_at_the_first_colon_and_bare_ones_are_claude() {
        assert_eq!(parse_ref("sonnet"), Some(("claude", "sonnet")));
        assert_eq!(
            parse_ref("claude-opus-4-1"),
            Some(("claude", "claude-opus-4-1"))
        );
        assert_eq!(
            parse_ref("ollama:qwen3.8:27b"),
            Some(("ollama", "qwen3.8:27b"))
        );
        assert_eq!(
            parse_ref("ollama:huihui_ai/qwen3.8-abliterated:27b"),
            Some(("ollama", "huihui_ai/qwen3.8-abliterated:27b"))
        );
        assert_eq!(
            parse_ref("openrouter:meta-llama/llama-3.3-70b-instruct:free"),
            Some(("openrouter", "meta-llama/llama-3.3-70b-instruct:free"))
        );
        assert_eq!(parse_ref(""), None);
        assert_eq!(parse_ref(":x"), None);
        assert_eq!(parse_ref("ollama:"), None);
        assert_eq!(parse_ref("two words"), None);
    }

    #[test]
    fn a_bare_local_id_is_not_a_model_of_any_provider() {
        // `qwen3.8:27b` reads as the provider `qwen3.8`, which does not exist.
        assert!(resolve("qwen3.8:27b").is_none());
        assert!(resolve("ollama:unknown").is_none());
        assert!(resolve("nobody:sonnet").is_none());
    }

    #[test]
    fn every_catalog_ref_resolves_to_its_own_entry() {
        for m in MODELS {
            let (p, found) = resolve(m.model_ref).expect(m.model_ref);
            assert_eq!(p.id, m.provider);
            assert_eq!(found, Some(m));
            assert!((1..=5).contains(&m.tier));
        }
        // Any full Claude id resolves without a catalog entry.
        let (p, m) = resolve("claude-sonnet-4-5").unwrap();
        assert_eq!((p.id, m), ("claude", None));
    }

    #[test]
    fn the_two_local_models_are_free_local_with_tools_and_one_is_unrestricted() {
        let (_, q) = resolve("ollama:qwen3.8:27b").unwrap();
        let q = q.unwrap();
        assert_eq!(
            (q.location, q.restricted, q.tier, q.cost, q.tools),
            (Location::Local, true, 2, Cost::Free, true)
        );
        let (_, a) = resolve("ollama:huihui_ai/qwen3.8-abliterated:27b").unwrap();
        let a = a.unwrap();
        assert_eq!(
            (a.location, a.restricted, a.tier, a.cost, a.tools),
            (Location::Local, false, 1, Cost::Free, true)
        );
    }

    #[test]
    fn unrestricted_models_come_most_capable_tier_first_then_in_registry_order() {
        let refs = |tools| -> Vec<&str> {
            unrestricted_models(tools)
                .iter()
                .map(|m| m.model_ref)
                .collect()
        };
        assert_eq!(
            refs(true),
            ["ollama:huihui_ai/qwen3.8-abliterated:27b"],
            "the registry's unrestricted model with tools"
        );
        assert_eq!(refs(false), refs(true));
        assert!(unrestricted_models(false).iter().all(|m| !m.restricted));

        let model = |model_ref, tier, tools, restricted| ModelInfo {
            model_ref,
            tier,
            tools,
            restricted,
            ..*MODELS.iter().find(|m| m.model_ref == "sonnet").unwrap()
        };
        let list = [
            model("a", 1, true, false),
            model("b", 3, false, false),
            model("c", 3, true, false),
            model("d", 5, true, true),
            model("e", 3, true, false),
            model("f", 2, true, false),
        ];
        let order = |tools| -> Vec<&str> {
            unrestricted_in(&list, tools)
                .iter()
                .map(|m| m.model_ref)
                .collect()
        };
        assert_eq!(order(false), ["b", "c", "e", "f", "a"]);
        assert_eq!(order(true), ["c", "e", "f", "a"]);
    }

    #[test]
    fn text_roles_take_any_model_and_tool_roles_only_the_clis() {
        assert_eq!(role_needs("briefer"), Needs::Tools, "no such role any more");
        assert_eq!(role_needs("head"), Needs::Tools);
        assert_eq!(role_needs("coach"), Needs::Text);
        assert_eq!(role_needs("writer"), Needs::Text);
        assert_eq!(role_needs("starling"), Needs::Tools);
        assert_eq!(role_needs("lead"), Needs::Tools);
        for (v, tools, text) in [
            ("sonnet", true, true),
            ("ollama:qwen3.8:27b", true, true),
            ("openai:gpt-5", false, true),
            ("openrouter:openai/gpt-5-mini", false, true),
            ("ollama:unknown", false, false),
            ("qwen3.8:27b", false, false),
            ("", false, false),
        ] {
            assert_eq!(valid_for(&json!(v), Needs::Tools), tools, "{v} for tools");
            assert_eq!(valid_for(&json!(v), Needs::Text), text, "{v} for text");
        }
        assert!(!valid_for(&json!(3), Needs::Text));
    }

    #[test]
    fn efforts_follow_what_each_provider_takes() {
        assert_eq!(effort_for("opus", "max"), "max");
        assert_eq!(effort_for("ollama:qwen3.8:27b", "high"), "");
        assert_eq!(effort_for("openai:gpt-5", "medium"), "medium");
        assert_eq!(effort_for("openai:gpt-5", "xhigh"), "high");
        assert_eq!(effort_for("openai:gpt-5", "max"), "high");
        assert_eq!(effort_for("openai:gpt-5", ""), "");
        assert_eq!(effort_for("xai:grok-4", "high"), "");
    }

    #[test]
    fn metered_calls_cost_their_list_price() {
        let (_, m) = resolve("openai:gpt-5").unwrap();
        let cost = metered_cost(m.unwrap(), 1_000_000, 100_000);
        assert!((cost - 2.25).abs() < 1e-9, "{cost}");
        let (_, q) = resolve("ollama:qwen3.8:27b").unwrap();
        assert_eq!(metered_cost(q.unwrap(), 1_000_000, 1_000_000), 0.0);
    }
}
