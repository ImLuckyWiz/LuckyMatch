use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::CoreError;

/// Runtime configuration for `LuckyMatchEngine`.
///
/// Storage paths (`cache_dir`, `custom_lyrics_dir`) are injected by the host
/// application so `luckymatch-core` stays portable across Windows and Android.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LuckyMatchConfig {
    pub spotify_client_id: Option<String>,
    pub spotify_client_secret: Option<String>,
    pub spicy_lyrics_api_key: Option<String>,
    pub cache_dir: Option<PathBuf>,
    pub custom_lyrics_dir: Option<PathBuf>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct RawConfigFile {
    #[serde(
        rename = "spotifyClientId",
        alias = "clientId",
        skip_serializing_if = "Option::is_none"
    )]
    spotify_client_id: Option<String>,
    #[serde(
        rename = "spotifyClientSecret",
        alias = "clientSecret",
        skip_serializing_if = "Option::is_none"
    )]
    spotify_client_secret: Option<String>,
    #[serde(
        rename = "spicyLyricsApiKey",
        skip_serializing_if = "Option::is_none"
    )]
    spicy_lyrics_api_key: Option<String>,
    #[serde(rename = "cacheDir", skip_serializing_if = "Option::is_none")]
    cache_dir: Option<String>,
    #[serde(rename = "customLyricsDir", skip_serializing_if = "Option::is_none")]
    custom_lyrics_dir: Option<String>,
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn env_non_empty(key: &str) -> Option<String> {
    non_empty(std::env::var(key).ok())
}

impl LuckyMatchConfig {
    /// Load configuration from `config_path` (or `./config.json` if it exists),
    /// then override any non-empty credentials from environment variables:
    /// `SPOTIFY_CLIENT_ID`, `SPOTIFY_CLIENT_SECRET`, `SPICY_LYRICS_API_KEY`.
    pub fn load(config_path: Option<&Path>) -> Self {
        let mut cfg = Self::default();

        let candidate_path = config_path
            .map(PathBuf::from)
            .or_else(|| {
                let default = PathBuf::from("config.json");
                default.exists().then_some(default)
            });

        if let Some(path) = candidate_path {
            match std::fs::read_to_string(&path) {
                Ok(raw) => {
                    let clean = raw.trim_start_matches('\u{FEFF}');
                    match serde_json::from_str::<RawConfigFile>(clean) {
                        Ok(parsed) => {
                            cfg.spotify_client_id = non_empty(parsed.spotify_client_id);
                            cfg.spotify_client_secret = non_empty(parsed.spotify_client_secret);
                            cfg.spicy_lyrics_api_key = non_empty(parsed.spicy_lyrics_api_key);
                            cfg.cache_dir = non_empty(parsed.cache_dir).map(PathBuf::from);
                            cfg.custom_lyrics_dir =
                                non_empty(parsed.custom_lyrics_dir).map(PathBuf::from);
                        }
                        Err(err) => {
                            tracing::warn!(
                                "Failed to parse config file {}: {err}",
                                path.display()
                            );
                        }
                    }
                }
                Err(err) => {
                    tracing::warn!("Failed to read config file {}: {err}", path.display());
                }
            }
        }

        if let Some(v) = env_non_empty("SPOTIFY_CLIENT_ID") {
            cfg.spotify_client_id = Some(v);
        }
        if let Some(v) = env_non_empty("SPOTIFY_CLIENT_SECRET") {
            cfg.spotify_client_secret = Some(v);
        }
        if let Some(v) = env_non_empty("SPICY_LYRICS_API_KEY") {
            cfg.spicy_lyrics_api_key = Some(v);
        }

        cfg
    }

    pub fn has_spotify_credentials(&self) -> bool {
        self.spotify_client_id.is_some() && self.spotify_client_secret.is_some()
    }

    /// Save configuration to `path` in camelCase `config.json` format, creating parent directories
    /// if necessary. Blank/whitespace-only fields are omitted.
    pub fn save(&self, path: &Path) -> Result<(), CoreError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }

        let raw = RawConfigFile {
            spotify_client_id: non_empty(self.spotify_client_id.clone()),
            spotify_client_secret: non_empty(self.spotify_client_secret.clone()),
            spicy_lyrics_api_key: non_empty(self.spicy_lyrics_api_key.clone()),
            cache_dir: self
                .cache_dir
                .as_ref()
                .and_then(|p| non_empty(Some(p.to_string_lossy().into_owned()))),
            custom_lyrics_dir: self
                .custom_lyrics_dir
                .as_ref()
                .and_then(|p| non_empty(Some(p.to_string_lossy().into_owned()))),
        };

        let serialized = serde_json::to_string_pretty(&raw)
            .map_err(|e| CoreError::Json(format!("failed to serialize config: {e}")))?;
        std::fs::write(path, serialized)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_config_even_with_utf8_bom() {
        let dir = std::env::temp_dir().join("luckymatch_bom_test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("config_bom.json");
        let content = "\u{FEFF}{\"spotifyClientId\":\"id123\",\"spotifyClientSecret\":\"sec456\",\"spicyLyricsApiKey\":\"sp789\"}";
        std::fs::write(&path, content).unwrap();

        let cfg = LuckyMatchConfig::load(Some(&path));
        assert_eq!(cfg.spotify_client_id.as_deref(), Some("id123"));
        assert_eq!(cfg.spotify_client_secret.as_deref(), Some("sec456"));
        assert_eq!(cfg.spicy_lyrics_api_key.as_deref(), Some("sp789"));

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn saves_and_reloads_config_json() {
        let dir = std::env::temp_dir().join(format!("luckymatch_cfg_save_{}", std::process::id()));
        let path = dir.join("nested").join("config.json");
        let cfg = LuckyMatchConfig {
            spotify_client_id: Some("  cid_abc  ".to_string()),
            spotify_client_secret: Some("csec_xyz".to_string()),
            spicy_lyrics_api_key: Some("   ".to_string()),
            cache_dir: None,
            custom_lyrics_dir: None,
        };

        cfg.save(&path).expect("save config");
        let raw = std::fs::read_to_string(&path).expect("read saved config");
        assert!(raw.contains("\"spotifyClientId\": \"cid_abc\""));
        assert!(raw.contains("\"spotifyClientSecret\": \"csec_xyz\""));
        assert!(!raw.contains("spicyLyricsApiKey"));

        let parsed: RawConfigFile = serde_json::from_str(&raw).expect("parse saved config");
        assert_eq!(parsed.spotify_client_id.as_deref(), Some("cid_abc"));
        assert_eq!(parsed.spotify_client_secret.as_deref(), Some("csec_xyz"));
        assert_eq!(parsed.spicy_lyrics_api_key, None);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
