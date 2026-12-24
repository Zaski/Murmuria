//! Whether each provider and model can take work now: the Claude CLI found (and its limit), Ollama up and each
//! local model pulled, loaded or still downloading, and each OpenAI-compatible provider connected and offering its
//! models. Answers are codes for the panel to word: no local paths and no provider text. Kept for a while, so the
//! panel's polling stays cheap.

use std::time::{Duration, Instant};

use serde::Serialize;

use crate::ollama::{OllamaError, same_model, version_ok};
use crate::providers::{self, Location, ModelInfo, ProviderInfo, ProviderKind};
use crate::runner::Models;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelHealth {
    #[serde(flatten)]
    pub info: ModelInfo,
    /// ready | loaded | downloading | missing | offered | not_offered | unknown
    pub state: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProviderHealth {
    pub id: &'static str,
    pub name: &'static str,
    /// claude_cli | ollama | openai_compatible
    pub kind: &'static str,
    pub location: Location,
    pub needs_key: bool,
    pub has_key: bool,
    /// The first characters of the stored key.
    pub key_hint: Option<String>,
    /// ready | missing | limited | down | too_old | not_connected | refused | unreachable
    pub state: &'static str,
    pub version: Option<String>,
    /// When Claude's limit lifts (ms), while one is in force.
    pub limit_until: Option<i64>,
    pub models: Vec<ModelHealth>,
}

/// How long an answer is kept.
fn keep(kind: ProviderKind) -> Duration {
    match kind {
        ProviderKind::ClaudeCli => Duration::from_secs(5 * 60),
        ProviderKind::Ollama => Duration::from_secs(5),
        ProviderKind::OpenAiCompatible { .. } => Duration::from_secs(10 * 60),
    }
}

fn base(
    p: &'static ProviderInfo,
    state: &'static str,
    model_state: &'static str,
) -> ProviderHealth {
    ProviderHealth {
        id: p.id,
        name: p.name,
        kind: p.kind.code(),
        location: p.location,
        needs_key: p.needs_key,
        has_key: false,
        key_hint: None,
        state,
        version: None,
        limit_until: None,
        models: providers::models_of(p.id)
            .map(|m| ModelHealth {
                info: *m,
                state: model_state,
            })
            .collect(),
    }
}

/// `claude --version`, with no console window, stdin closed, its output in `health.log` and at most 15 s.
async fn claude_version(models: &Models) -> Option<String> {
    let exe = models.claude.as_ref()?;
    let mut cmd = tokio::process::Command::new(exe);
    cmd.arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // no console window
    let out = tokio::time::timeout(Duration::from_secs(15), cmd.output()).await;
    let log = models.logs.as_ref().and_then(|d| {
        crate::claude::Log::open(
            &d.join("health.log"),
            "Claude CLI version check",
            crate::claude::LOG_LIMIT,
        )
    });
    match out {
        Ok(Ok(o)) => {
            if let Some(l) = &log {
                l.write(&o.stdout);
                l.write(&o.stderr);
                l.write(format!("-- exited with {}\n", o.status).as_bytes());
            }
            let text = String::from_utf8_lossy(&o.stdout);
            Some(
                text.split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
            )
        }
        Ok(Err(e)) => {
            if let Some(l) = &log {
                l.write(format!("-- cannot start: {e}\n").as_bytes());
            }
            None
        }
        Err(_) => {
            if let Some(l) = &log {
                l.write(b"-- no answer in 15 s\n");
            }
            // It exists but is slow: still there.
            Some(String::new())
        }
    }
}

async fn check_claude(models: &Models, p: &'static ProviderInfo) -> ProviderHealth {
    match claude_version(models).await {
        None => base(p, "missing", "unknown"),
        Some(v) => ProviderHealth {
            version: Some(v).filter(|v| !v.is_empty()),
            ..base(p, "ready", "ready")
        },
    }
}

async fn check_ollama(models: &Models, p: &'static ProviderInfo) -> ProviderHealth {
    let o = &models.ollama;
    let version = match o.version().await {
        Ok(v) => v,
        Err(OllamaError::Down) => return base(p, "down", "unknown"),
        Err(OllamaError::Bad(_)) => String::new(),
    };
    if !version.is_empty() && !version_ok(&version, crate::ollama::MIN_VERSION) {
        return ProviderHealth {
            version: Some(version),
            ..base(p, "too_old", "unknown")
        };
    }
    let pulled = o.tags().await.unwrap_or_default();
    let loaded = o.ps().await.unwrap_or_default();
    let downloading = o.downloading();
    let mut h = ProviderHealth {
        version: Some(version).filter(|v| !v.is_empty()),
        ..base(p, "ready", "unknown")
    };
    for m in &mut h.models {
        let has = |list: &[String]| list.iter().any(|x| same_model(x, m.info.id));
        m.state = if has(&loaded) {
            "loaded"
        } else if has(&pulled) {
            "ready"
        } else if downloading {
            "downloading"
        } else {
            "missing"
        };
    }
    h
}

async fn check_remote(models: &Models, p: &'static ProviderInfo) -> ProviderHealth {
    let Some(key) = models.keys.get(p.id) else {
        return base(p, "not_connected", "unknown");
    };
    match crate::openai::models(&models.http, p, &models.base_url(p), &key).await {
        Ok(ids) => {
            let mut h = base(p, "ready", "unknown");
            for m in &mut h.models {
                m.state = if ids.iter().any(|i| i == m.info.id) {
                    "offered"
                } else {
                    "not_offered"
                };
            }
            h
        }
        Err(crate::claude::CallError::Failed(_)) => base(p, "refused", "unknown"),
        Err(_) => base(p, "unreachable", "unknown"),
    }
}

/// The health of every provider, in catalog order. `refresh` asks every provider again.
pub async fn health(
    models: &Models,
    limits: &crate::usage::Limits,
    refresh: bool,
) -> Vec<ProviderHealth> {
    let now = Instant::now();
    let mut all = Vec::new();
    for p in providers::PROVIDERS {
        let kept = models
            .health
            .lock()
            .ok()
            .and_then(|h| h.get(p.id).cloned())
            .filter(|(at, _)| !refresh && now.duration_since(*at) < keep(p.kind))
            .map(|(_, h)| h);
        let mut h = match kept {
            Some(h) => h,
            None => {
                let fresh = match p.kind {
                    ProviderKind::ClaudeCli => check_claude(models, p).await,
                    ProviderKind::Ollama => check_ollama(models, p).await,
                    ProviderKind::OpenAiCompatible { .. } => check_remote(models, p).await,
                };
                if let Ok(mut c) = models.health.lock() {
                    c.insert(p.id, (Instant::now(), fresh.clone()));
                }
                fresh
            }
        };
        // What changes without asking the provider is read every time.
        h.has_key = models.keys.has(p.id);
        h.key_hint = models.keys.hint(p.id);
        if p.kind == ProviderKind::ClaudeCli
            && h.state != "missing"
            && let Some(l) = crate::usage::active(limits, "claude", crate::db::now_ms())
        {
            h.state = "limited";
            h.limit_until = Some(l.until);
        }
        all.push(h);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ollama::testing::{Mock, closed_port, serve};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    fn find<'a>(all: &'a [ProviderHealth], id: &str) -> &'a ProviderHealth {
        all.iter().find(|h| h.id == id).unwrap()
    }

    fn model<'a>(h: &'a ProviderHealth, id: &str) -> &'a str {
        h.models.iter().find(|m| m.info.id == id).unwrap().state
    }

    #[tokio::test]
    async fn ollama_reports_each_local_model_pulled_loaded_downloading_or_missing() {
        let dir = crate::db::tests::temp_dir("health-ollama");
        let url = serve(Mock {
            version: "0.40.25".into(),
            pulled: vec!["qwen3.8:27b".into()],
            loaded: Arc::new(Mutex::new(vec!["qwen3.8:27b".into()])),
            ..Default::default()
        })
        .await;
        let models = Models::for_tests(&url, HashMap::new(), &dir);
        let limits = crate::usage::Limits::default();
        let all = health(&models, &limits, false).await;
        let o = find(&all, "ollama");
        assert_eq!((o.state, o.version.as_deref()), ("ready", Some("0.40.25")));
        assert_eq!(model(o, "qwen3.8:27b"), "loaded");
        assert_eq!(model(o, "huihui_ai/qwen3.8-abliterated:27b"), "missing");
        let blobs = dir.join("ollama-models").join("blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        std::fs::write(blobs.join("sha256-9-partial"), "").unwrap();
        // Kept a few seconds, unless asked again.
        let kept = health(&models, &limits, false).await;
        assert_eq!(
            model(find(&kept, "ollama"), "huihui_ai/qwen3.8-abliterated:27b"),
            "missing"
        );
        let fresh = health(&models, &limits, true).await;
        assert_eq!(
            model(find(&fresh, "ollama"), "huihui_ai/qwen3.8-abliterated:27b"),
            "downloading"
        );
        // Claude without its CLI.
        assert_eq!(find(&fresh, "claude").state, "missing");

        let old = serve(Mock {
            version: "0.9.0".into(),
            ..Default::default()
        })
        .await;
        let all = health(
            &Models::for_tests(&old, HashMap::new(), &dir),
            &limits,
            true,
        )
        .await;
        assert_eq!(find(&all, "ollama").state, "too_old");
        let down = closed_port().await;
        let all = health(
            &Models::for_tests(&down, HashMap::new(), &dir),
            &limits,
            true,
        )
        .await;
        let o = find(&all, "ollama");
        assert_eq!((o.state, model(o, "qwen3.8:27b")), ("down", "unknown"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_remote_provider_is_not_connected_until_it_has_a_key() {
        let dir = crate::db::tests::temp_dir("health-remote");
        let (base, _) =
            crate::openai::testing::serve(200, serde_json::json!({}), vec!["gpt-5"]).await;
        let models = Models::for_tests(
            &closed_port().await,
            HashMap::from([("openai".to_owned(), base)]),
            &dir,
        );
        let limits = crate::usage::Limits::default();
        let all = health(&models, &limits, false).await;
        let o = find(&all, "openai");
        assert_eq!(
            (o.state, o.has_key, o.key_hint.clone()),
            ("not_connected", false, None)
        );
        let key = ["sk-", "proj-", &"Qw8".repeat(12)].concat();
        models.keys.set("openai", &key).unwrap();
        models.forget_health("openai");
        let all = health(&models, &limits, false).await;
        let o = find(&all, "openai");
        assert_eq!((o.state, o.has_key), ("ready", true));
        assert_eq!(model(o, "gpt-5"), "offered");
        assert_eq!(model(o, "gpt-5-mini"), "not_offered");
        let text = serde_json::to_string(&all).unwrap();
        assert!(!text.contains(&key), "the key never leaves");
        assert!(
            !text.contains(&dir.to_string_lossy().to_string()),
            "no local paths"
        );
        assert!(!text.contains(":\\") && !text.contains("/tmp/"), "{text}");
        assert!(text.contains("\"ref\":\"openai:gpt-5\""));

        let (refusing, _) = crate::openai::testing::serve(401, serde_json::json!({}), vec![]).await;
        let models = Models::for_tests(
            &closed_port().await,
            HashMap::from([("openai".to_owned(), refusing)]),
            &dir,
        );
        let all = health(&models, &limits, false).await;
        assert_eq!(find(&all, "openai").state, "refused");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
