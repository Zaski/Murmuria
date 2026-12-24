//! Ollama on this computer: whether it answers, which models are pulled and loaded, and unloading one so only one
//! local model is in memory at a time.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

/// The oldest Ollama that speaks the Anthropic Messages API the Claude CLI needs.
pub const MIN_VERSION: &str = "0.14.0";

const TIMEOUT: Duration = Duration::from_secs(5);

/// Where Ollama listens: MURMURIA_OLLAMA_URL, else its default address.
pub fn default_url() -> String {
    std::env::var("MURMURIA_OLLAMA_URL")
        .ok()
        .map(|u| u.trim().trim_end_matches('/').to_owned())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:11434".to_owned())
}

/// Where Ollama keeps its models: OLLAMA_MODELS, else the user's `.ollama/models`, else (Linux, Debian's service
/// install) the system folder.
pub fn default_models_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("OLLAMA_MODELS").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d));
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let user = home.map(|h| Path::new(&h).join(".ollama").join("models"));
    if let Some(u) = user.as_ref().filter(|u| u.is_dir()) {
        return Some(u.clone());
    }
    if cfg!(target_os = "linux") {
        let system = PathBuf::from("/usr/share/ollama/.ollama/models");
        if system.is_dir() {
            return Some(system);
        }
    }
    user
}

/// Whether a pull is under way: Ollama leaves `*-partial*` files in `blobs` until each layer is complete. It cannot
/// tell which model the download is for.
pub fn download_in_progress(models_dir: &Path) -> bool {
    std::fs::read_dir(models_dir.join("blobs"))
        .map(|d| {
            d.flatten()
                .any(|e| e.file_name().to_string_lossy().contains("-partial"))
        })
        .unwrap_or(false)
}

/// A model name with its tag: a name without one is `:latest`.
pub fn full_name(name: &str) -> String {
    let last = name.rsplit('/').next().unwrap_or(name);
    if last.contains(':') {
        name.to_owned()
    } else {
        format!("{name}:latest")
    }
}

pub fn same_model(a: &str, b: &str) -> bool {
    full_name(a) == full_name(b)
}

/// Whether `version` is at least `min`, comparing numbers part by part (`0.9.2` is older than `0.14.0`).
pub fn version_ok(version: &str, min: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        v.trim()
            .trim_start_matches('v')
            .split(['.', '-', '+'])
            .take(3)
            .map(|p| {
                p.chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0)
            })
            .collect()
    };
    let (mut a, mut b) = (parts(version), parts(min));
    a.resize(3, 0);
    b.resize(3, 0);
    a >= b
}

#[derive(Debug, Clone, PartialEq)]
pub enum OllamaError {
    /// Nothing answers at its address.
    Down,
    /// It answered, but not as expected.
    Bad(String),
}

#[derive(Clone)]
pub struct Ollama {
    pub url: String,
    pub models_dir: Option<PathBuf>,
    http: reqwest::Client,
}

impl Ollama {
    pub fn new(http: reqwest::Client, url: String, models_dir: Option<PathBuf>) -> Self {
        Self {
            url: url.trim_end_matches('/').to_owned(),
            models_dir,
            http,
        }
    }

    async fn get(&self, path: &str) -> Result<Value, OllamaError> {
        let r = self
            .http
            .get(format!("{}{path}", self.url))
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(|_| OllamaError::Down)?;
        if !r.status().is_success() {
            return Err(OllamaError::Bad(format!("{path}: {}", r.status())));
        }
        r.json()
            .await
            .map_err(|e| OllamaError::Bad(format!("{path}: {e}")))
    }

    pub async fn version(&self) -> Result<String, OllamaError> {
        let v = self.get("/api/version").await?;
        Ok(v["version"].as_str().unwrap_or_default().to_owned())
    }

    fn names(v: &Value) -> Vec<String> {
        v["models"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| m["name"].as_str().or_else(|| m["model"].as_str()))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The models pulled.
    pub async fn tags(&self) -> Result<Vec<String>, OllamaError> {
        Ok(Self::names(&self.get("/api/tags").await?))
    }

    /// The models loaded in memory now.
    pub async fn ps(&self) -> Result<Vec<String>, OllamaError> {
        Ok(Self::names(&self.get("/api/ps").await?))
    }

    /// Take a model out of memory now.
    pub async fn unload(&self, model: &str) -> Result<(), OllamaError> {
        let r = self
            .http
            .post(format!("{}/api/generate", self.url))
            .timeout(Duration::from_secs(30))
            .json(&json!({"model": model, "keep_alive": 0}))
            .send()
            .await
            .map_err(|_| OllamaError::Down)?;
        if r.status().is_success() {
            Ok(())
        } else {
            Err(OllamaError::Bad(format!("unload: {}", r.status())))
        }
    }

    pub fn downloading(&self) -> bool {
        self.models_dir.as_deref().is_some_and(download_in_progress)
    }
}

/// Where a local model stands before a call.
#[derive(Debug, Clone, PartialEq)]
pub enum Readiness {
    /// Pulled; `loaded` when it is in memory already.
    Ready { loaded: bool },
    /// Not pulled, and a pull is under way.
    Downloading,
    /// Not pulled, and nothing is downloading.
    Missing,
    /// Ollama does not answer.
    Down,
    /// Ollama is older than [`MIN_VERSION`]; holds its version.
    TooOld(String),
}

impl Ollama {
    pub async fn readiness(&self, model: &str) -> Readiness {
        let version = match self.version().await {
            Ok(v) => v,
            Err(OllamaError::Down) => return Readiness::Down,
            Err(OllamaError::Bad(_)) => String::new(),
        };
        if !version.is_empty() && !version_ok(&version, MIN_VERSION) {
            return Readiness::TooOld(version);
        }
        let pulled = match self.tags().await {
            Ok(t) => t,
            Err(OllamaError::Down) => return Readiness::Down,
            Err(OllamaError::Bad(_)) => vec![],
        };
        if pulled.iter().any(|p| same_model(p, model)) {
            let loaded = self
                .ps()
                .await
                .unwrap_or_default()
                .iter()
                .any(|p| same_model(p, model));
            Readiness::Ready { loaded }
        } else if self.downloading() {
            Readiness::Downloading
        } else {
            Readiness::Missing
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::sync::{Arc, Mutex};

    use axum::Json;
    use axum::routing::{get, post};
    use serde_json::{Value, json};

    /// What a mock Ollama answers, and what it was asked to unload.
    #[derive(Clone, Default)]
    pub(crate) struct Mock {
        pub(crate) version: String,
        pub(crate) pulled: Vec<String>,
        pub(crate) loaded: Arc<Mutex<Vec<String>>>,
        pub(crate) unloaded: Arc<Mutex<Vec<Value>>>,
    }

    /// Serve `mock` on a free local port; its base URL.
    pub(crate) async fn serve(mock: Mock) -> String {
        let models = |names: &[String]| json!({"models": names.iter().map(|n| json!({"name": n, "model": n})).collect::<Vec<_>>()});
        let (v, pulled, loaded, unloaded) = (
            mock.version.clone(),
            mock.pulled.clone(),
            mock.loaded.clone(),
            mock.unloaded.clone(),
        );
        let loaded2 = loaded.clone();
        let app = axum::Router::new()
            .route(
                "/api/version",
                get(move || {
                    let v = v.clone();
                    async move { Json(json!({"version": v})) }
                }),
            )
            .route(
                "/api/tags",
                get(move || {
                    let p = pulled.clone();
                    async move { Json(models(&p)) }
                }),
            )
            .route(
                "/api/ps",
                get(move || {
                    let l = loaded.lock().unwrap().clone();
                    async move { Json(models(&l)) }
                }),
            )
            .route(
                "/api/generate",
                post(move |Json(body): Json<Value>| {
                    let (u, l) = (unloaded.clone(), loaded2.clone());
                    async move {
                        if body["keep_alive"] == json!(0) {
                            let m = body["model"].as_str().unwrap_or_default().to_owned();
                            l.lock().unwrap().retain(|x| x != &m);
                        }
                        u.lock().unwrap().push(body);
                        Json(json!({"done": true}))
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        url
    }

    /// The address of a port where nothing listens.
    pub(crate) async fn closed_port() -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        drop(l);
        url
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn client(url: String, dir: Option<PathBuf>) -> Ollama {
        Ollama::new(reqwest::Client::new(), url, dir)
    }

    #[test]
    fn versions_compare_by_number_and_names_by_tag() {
        assert!(version_ok("0.14.0", MIN_VERSION));
        assert!(version_ok("0.40.25", MIN_VERSION));
        assert!(version_ok("1.0", MIN_VERSION));
        assert!(!version_ok("0.9.2", MIN_VERSION));
        assert!(!version_ok("0.13.9-rc1", MIN_VERSION));
        assert!(same_model("llama3", "llama3:latest"));
        assert!(same_model(
            "huihui_ai/qwen3.8-abliterated:27b",
            "huihui_ai/qwen3.8-abliterated:27b"
        ));
        assert!(!same_model("qwen3.8:27b", "qwen3.8:8b"));
        assert_eq!(full_name("ns/model"), "ns/model:latest");
    }

    #[tokio::test]
    async fn a_running_ollama_tells_its_version_its_models_and_what_is_loaded() {
        let mock = Mock {
            version: "0.40.25".into(),
            pulled: vec![
                "qwen3.8:27b".into(),
                "huihui_ai/qwen3.8-abliterated:27b".into(),
            ],
            loaded: std::sync::Arc::new(std::sync::Mutex::new(vec!["qwen3.8:27b".into()])),
            ..Default::default()
        };
        let o = client(serve(mock.clone()).await, None);
        assert_eq!(o.version().await.unwrap(), "0.40.25");
        assert_eq!(o.tags().await.unwrap().len(), 2);
        assert_eq!(o.ps().await.unwrap(), vec!["qwen3.8:27b".to_owned()]);
        assert_eq!(
            o.readiness("qwen3.8:27b").await,
            Readiness::Ready { loaded: true }
        );
        assert_eq!(
            o.readiness("huihui_ai/qwen3.8-abliterated:27b").await,
            Readiness::Ready { loaded: false }
        );
        o.unload("qwen3.8:27b").await.unwrap();
        assert!(o.ps().await.unwrap().is_empty());
        assert_eq!(
            mock.unloaded.lock().unwrap()[0],
            json!({"model": "qwen3.8:27b", "keep_alive": 0})
        );
    }

    #[tokio::test]
    async fn too_old_and_down_are_told_apart() {
        let old = client(
            serve(Mock {
                version: "0.9.0".into(),
                ..Default::default()
            })
            .await,
            None,
        );
        assert_eq!(
            old.readiness("qwen3.8:27b").await,
            Readiness::TooOld("0.9.0".into())
        );
        let down = client(closed_port().await, None);
        assert_eq!(down.version().await, Err(OllamaError::Down));
        assert_eq!(down.readiness("qwen3.8:27b").await, Readiness::Down);
    }

    #[tokio::test]
    async fn a_model_not_pulled_is_downloading_while_partial_blobs_exist() {
        let dir = crate::db::tests::temp_dir("ollama-models");
        std::fs::create_dir_all(dir.join("blobs")).unwrap();
        std::fs::write(dir.join("blobs").join("sha256-abc"), "done").unwrap();
        let url = serve(Mock {
            version: "0.40.0".into(),
            ..Default::default()
        })
        .await;
        let o = client(url, Some(dir.clone()));
        assert_eq!(o.readiness("qwen3.8:27b").await, Readiness::Missing);
        std::fs::write(dir.join("blobs").join("sha256-def-partial-0"), "half").unwrap();
        assert!(download_in_progress(&dir));
        assert_eq!(o.readiness("qwen3.8:27b").await, Readiness::Downloading);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
