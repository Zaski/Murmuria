//! Provider keys, kept in one file in the data folder and nowhere else: never in the database (so backups never hold
//! them), never in a log, a child process's environment or an API answer. The file's name matches the lookout's
//! rule for local files, so a copy that strays into a repository is caught.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// The file in the data folder.
pub const FILE_NAME: &str = "provider-secrets.json";

#[derive(Debug, Clone)]
pub struct KeyStore {
    /// None keeps no keys at all (tests, and a state built without a data folder).
    path: Option<PathBuf>,
}

impl KeyStore {
    /// The keys of a data folder.
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: Some(data_dir.join(FILE_NAME)),
        }
    }

    /// A store that holds nothing and refuses to keep anything.
    pub fn none() -> Self {
        Self { path: None }
    }

    /// Every key by provider id. A missing or broken file holds none.
    fn all(&self) -> Map<String, Value> {
        self.path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
    }

    fn save(&self, all: &Map<String, Value>) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Err(std::io::Error::other("no place to keep keys"));
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_vec_pretty(&Value::Object(all.clone()))
            .map_err(std::io::Error::other)?;
        std::fs::write(&tmp, text)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&tmp, path)
    }

    pub fn get(&self, provider: &str) -> Option<String> {
        self.all()
            .get(provider)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_owned)
    }

    pub fn has(&self, provider: &str) -> bool {
        self.get(provider).is_some()
    }

    /// Keep a provider's key, trimmed. An empty key is refused.
    pub fn set(&self, provider: &str, key: &str) -> std::io::Result<()> {
        let key = key.trim();
        if key.is_empty() {
            return Err(std::io::Error::other("empty key"));
        }
        let mut all = self.all();
        all.insert(provider.to_owned(), Value::String(key.to_owned()));
        self.save(&all)
    }

    pub fn remove(&self, provider: &str) -> std::io::Result<()> {
        let mut all = self.all();
        if all.remove(provider).is_some() {
            self.save(&all)?;
        }
        Ok(())
    }

    /// What the panel may show of a key: its first characters and an ellipsis.
    pub fn hint(&self, provider: &str) -> Option<String> {
        self.get(provider).map(|k| murmuria_lookout::mask(&k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use murmuria_lookout::{Rule, scan_blob, scan_text};

    /// Fake keys in each provider's format, built at run time so this file never matches the lookout itself.
    fn fakes() -> Vec<(&'static str, String, Rule)> {
        vec![
            (
                "openai",
                ["sk-", "proj-", &"a1B2".repeat(10)].concat(),
                Rule::OpenAiKey,
            ),
            (
                "gemini",
                ["AI", "za", &"Q7x_".repeat(8), "abc"].concat(),
                Rule::GoogleKey,
            ),
            (
                "xai",
                ["xa", "i-", &"Zq9W".repeat(11)].concat(),
                Rule::XaiKey,
            ),
            (
                "openrouter",
                ["sk-", "or-v1-", &"0a1b2c3d4e".repeat(5)].concat(),
                Rule::OpenRouterKey,
            ),
        ]
    }

    #[test]
    fn keys_round_trip_and_are_removed() {
        let dir = crate::db::tests::temp_dir("keys");
        let keys = KeyStore::new(&dir);
        assert_eq!(keys.get("openai"), None);
        let key = fakes()[0].1.clone();
        keys.set("openai", &format!("  {key}\n")).unwrap();
        assert_eq!(keys.get("openai").as_deref(), Some(key.as_str()));
        assert!(keys.has("openai") && !keys.has("gemini"));
        assert!(keys.set("gemini", "   ").is_err());
        let hint = keys.hint("openai").unwrap();
        assert_ne!(hint, key);
        assert!(hint.ends_with('…') && hint.chars().count() == 4);
        // A second store on the same folder reads the same file.
        assert!(KeyStore::new(&dir).has("openai"));
        keys.remove("openai").unwrap();
        assert_eq!(keys.get("openai"), None);
        keys.remove("openai").unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_file_holds_no_keys_and_no_store_keeps_none() {
        let dir = crate::db::tests::temp_dir("keys-broken");
        std::fs::write(dir.join(FILE_NAME), "{not json").unwrap();
        assert_eq!(KeyStore::new(&dir).get("openai"), None);
        assert!(KeyStore::none().set("openai", "x").is_err());
        assert_eq!(KeyStore::none().get("openai"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_lookout_catches_the_file_and_every_key_in_it() {
        let dir = crate::db::tests::temp_dir("keys-lookout");
        let keys = KeyStore::new(&dir);
        for (p, k, _) in fakes() {
            keys.set(p, &k).unwrap();
        }
        let bytes = std::fs::read(dir.join(FILE_NAME)).unwrap();
        for path in [FILE_NAME.to_owned(), format!("config/{FILE_NAME}")] {
            let found = scan_blob(&path, &bytes);
            assert_eq!(
                found.first().map(|f| f.rule),
                Some(Rule::LocalFile),
                "{path}"
            );
        }
        // Copied under another name, its contents still give each key away.
        let text = String::from_utf8(bytes).unwrap();
        let found: Vec<Rule> = scan_text("notes.txt", &text)
            .iter()
            .map(|f| f.rule)
            .collect();
        for (p, _, rule) in fakes() {
            assert!(found.contains(&rule), "{p}: {found:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
