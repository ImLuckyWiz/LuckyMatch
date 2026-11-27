use std::path::{Path, PathBuf};

use luckymatch_core::{LuckyMatchConfig, LyricsSource};
use serde::{Deserialize, Serialize};

use crate::audio_capture::CaptureSource;

pub const OVERLAY_OPACITY_MIN: f32 = 0.30;
pub const OVERLAY_OPACITY_MAX: f32 = 1.0;
pub const FULL_OPACITY_MIN: f32 = 0.50;
pub const FULL_OPACITY_MAX: f32 = 1.0;
pub const OVERLAY_PREV_LINES_MIN: usize = 0;
pub const OVERLAY_PREV_LINES_MAX: usize = 2;
pub const OVERLAY_NEXT_LINES_MIN: usize = 1;
pub const OVERLAY_NEXT_LINES_MAX: usize = 3;
pub const FONT_SCALE_MIN: f32 = 0.80;
pub const FONT_SCALE_MAX: f32 = 1.40;
pub const FONT_SCALE_SMALL: f32 = 0.85;
pub const FONT_SCALE_NORMAL: f32 = 1.0;
pub const FONT_SCALE_LARGE: f32 = 1.2;
pub const HOLD_GAP_MIN_SEC: f64 = 1.0;
pub const HOLD_GAP_MAX_SEC: f64 = 5.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopSettings {
    pub overlay_opacity: f32,
    pub full_opacity: f32,
    pub overlay_prev_lines: usize,
    pub overlay_next_lines: usize,
    pub font_scale: f32,
    pub show_background_vocals: bool,
    pub show_instrumental_dots: bool,
    pub auto_hide_overlay_controls: bool,
    pub hide_overlay_badges: bool,
    pub dynamic_accent: bool,
    pub default_source: CaptureSource,
    pub auto_sync_on_launch: bool,
    pub preferred_lyrics_provider: Option<LyricsSource>,
    pub hold_gap_sec: f64,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            overlay_opacity: 0.85,
            full_opacity: 1.0,
            overlay_prev_lines: 0,
            overlay_next_lines: 1,
            font_scale: FONT_SCALE_NORMAL,
            show_background_vocals: true,
            show_instrumental_dots: true,
            auto_hide_overlay_controls: false,
            hide_overlay_badges: false,
            dynamic_accent: true,
            default_source: CaptureSource::Loopback,
            auto_sync_on_launch: true,
            preferred_lyrics_provider: None,
            hold_gap_sec: 2.5,
        }
    }
}

impl DesktopSettings {
    pub fn clamp_in_place(&mut self) {
        let defaults = Self::default();
        self.overlay_opacity = if self.overlay_opacity.is_finite() {
            self.overlay_opacity
                .clamp(OVERLAY_OPACITY_MIN, OVERLAY_OPACITY_MAX)
        } else {
            defaults.overlay_opacity
        };
        self.full_opacity = if self.full_opacity.is_finite() {
            self.full_opacity.clamp(FULL_OPACITY_MIN, FULL_OPACITY_MAX)
        } else {
            defaults.full_opacity
        };
        self.overlay_prev_lines = self
            .overlay_prev_lines
            .clamp(OVERLAY_PREV_LINES_MIN, OVERLAY_PREV_LINES_MAX);
        self.overlay_next_lines = self
            .overlay_next_lines
            .clamp(OVERLAY_NEXT_LINES_MIN, OVERLAY_NEXT_LINES_MAX);
        self.font_scale = if self.font_scale.is_finite() {
            self.font_scale.clamp(FONT_SCALE_MIN, FONT_SCALE_MAX)
        } else {
            defaults.font_scale
        };
        self.hold_gap_sec = if self.hold_gap_sec.is_finite() {
            self.hold_gap_sec.clamp(HOLD_GAP_MIN_SEC, HOLD_GAP_MAX_SEC)
        } else {
            defaults.hold_gap_sec
        };
        if self.preferred_lyrics_provider == Some(LyricsSource::Cache) {
            self.preferred_lyrics_provider = None;
        }
    }

    pub fn sanitized(mut self) -> Self {
        self.clamp_in_place();
        self
    }

    pub fn active_opacity(&self, compact_mode: bool) -> f32 {
        if compact_mode {
            self.overlay_opacity
                .clamp(OVERLAY_OPACITY_MIN, OVERLAY_OPACITY_MAX)
        } else {
            self.full_opacity.clamp(FULL_OPACITY_MIN, FULL_OPACITY_MAX)
        }
    }

    pub fn overlay_window_height(&self) -> f32 {
        let total_lines = 1 + self.overlay_prev_lines + self.overlay_next_lines;
        let extra_lines = total_lines.saturating_sub(2) as f32;
        let font_boost = (self.font_scale - 1.0).max(0.0) * 55.0;
        let base = 250.0 + extra_lines * (38.0 * self.font_scale.max(0.9)) + font_boost;
        base.clamp(220.0, 520.0)
    }

    pub fn load() -> Self {
        let path = settings_path();
        Self::load_from_path(&path)
    }

    pub fn load_from_path(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let clean = raw.trim_start_matches('\u{FEFF}');
        match serde_json::from_str::<Self>(clean) {
            Ok(parsed) => parsed.sanitized(),
            Err(err) => {
                tracing::warn!(
                    "Failed to parse desktop settings at {}: {err}",
                    path.display()
                );
                Self::default()
            }
        }
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        let path = settings_path();
        self.save_to_path(&path)?;
        Ok(path)
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create settings directory: {e}"))?;
        }
        let clean = self.clone().sanitized();
        let json = serde_json::to_string_pretty(&clean)
            .map_err(|e| format!("failed to serialize settings: {e}"))?;
        std::fs::write(path, json).map_err(|e| format!("failed to write settings: {e}"))
    }
}

fn is_dev_checkout() -> bool {
    PathBuf::from("Cargo.toml").exists()
}

fn appdata_luckymatch_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("LuckyMatch"))
}

pub fn settings_path() -> PathBuf {
    resolve_settings_path(is_dev_checkout(), appdata_luckymatch_dir())
}

pub fn writable_config_path() -> PathBuf {
    resolve_writable_config_path(is_dev_checkout(), appdata_luckymatch_dir())
}

pub fn resolve_settings_path(is_dev: bool, appdata_dir: Option<PathBuf>) -> PathBuf {
    if is_dev {
        PathBuf::from("settings.json")
    } else if let Some(dir) = appdata_dir {
        dir.join("settings.json")
    } else {
        PathBuf::from("settings.json")
    }
}

pub fn resolve_writable_config_path(is_dev: bool, appdata_dir: Option<PathBuf>) -> PathBuf {
    if is_dev {
        PathBuf::from("config.json")
    } else if let Some(dir) = appdata_dir {
        dir.join("config.json")
    } else {
        PathBuf::from("config.json")
    }
}

pub fn save_desktop_credentials_to_path(
    path: &Path,
    credentials: &LuckyMatchConfig,
    fallback_cache_dir: Option<PathBuf>,
    fallback_custom_dir: Option<PathBuf>,
) -> Result<(), String> {
    let existing = if path.exists() {
        LuckyMatchConfig::load(Some(path))
    } else {
        LuckyMatchConfig::default()
    };

    let merged = LuckyMatchConfig {
        spotify_client_id: credentials.spotify_client_id.clone(),
        spotify_client_secret: credentials.spotify_client_secret.clone(),
        spicy_lyrics_api_key: credentials.spicy_lyrics_api_key.clone(),
        cache_dir: existing.cache_dir.or(fallback_cache_dir),
        custom_lyrics_dir: existing.custom_lyrics_dir.or(fallback_custom_dir),
    };

    merged
        .save(path)
        .map_err(|e| format!("failed to save config.json: {e}"))
}

pub fn save_desktop_credentials(
    credentials: &LuckyMatchConfig,
    fallback_cache_dir: Option<PathBuf>,
    fallback_custom_dir: Option<PathBuf>,
) -> Result<PathBuf, String> {
    let path = writable_config_path();
    save_desktop_credentials_to_path(&path, credentials, fallback_cache_dir, fallback_custom_dir)?;
    Ok(path)
}

pub fn open_folder_in_file_manager(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_specification() {
        let s = DesktopSettings::default();
        assert!((s.overlay_opacity - 0.85).abs() < 1e-6);
        assert!((s.full_opacity - 1.0).abs() < 1e-6);
        assert_eq!(s.overlay_prev_lines, 0);
        assert_eq!(s.overlay_next_lines, 1);
        assert!((s.font_scale - 1.0).abs() < 1e-6);
        assert!(s.show_background_vocals);
        assert!(s.show_instrumental_dots);
        assert!(!s.auto_hide_overlay_controls);
        assert!(!s.hide_overlay_badges);
        assert!(s.dynamic_accent);
        assert_eq!(s.default_source, CaptureSource::Loopback);
        assert!(s.auto_sync_on_launch);
        assert_eq!(s.preferred_lyrics_provider, None);
        assert!((s.hold_gap_sec - 2.5).abs() < 1e-6);
    }

    #[test]
    fn clamps_out_of_range_and_non_finite_values() {
        let mut s = DesktopSettings {
            overlay_opacity: 0.05,
            full_opacity: 2.5,
            overlay_prev_lines: 99,
            overlay_next_lines: 0,
            font_scale: 0.2,
            hold_gap_sec: 12.0,
            preferred_lyrics_provider: Some(LyricsSource::Cache),
            ..Default::default()
        };
        s.clamp_in_place();

        assert!((s.overlay_opacity - OVERLAY_OPACITY_MIN).abs() < 1e-6);
        assert!((s.full_opacity - FULL_OPACITY_MAX).abs() < 1e-6);
        assert_eq!(s.overlay_prev_lines, OVERLAY_PREV_LINES_MAX);
        assert_eq!(s.overlay_next_lines, OVERLAY_NEXT_LINES_MIN);
        assert!((s.font_scale - FONT_SCALE_MIN).abs() < 1e-6);
        assert!((s.hold_gap_sec - HOLD_GAP_MAX_SEC).abs() < 1e-6);
        assert_eq!(s.preferred_lyrics_provider, None);

        let nan_settings = DesktopSettings {
            overlay_opacity: f32::NAN,
            full_opacity: f32::INFINITY,
            font_scale: f32::NEG_INFINITY,
            hold_gap_sec: f64::NAN,
            ..Default::default()
        }
        .sanitized();
        assert!((nan_settings.overlay_opacity - 0.85).abs() < 1e-6);
        assert!((nan_settings.full_opacity - 1.0).abs() < 1e-6);
        assert!((nan_settings.font_scale - 1.0).abs() < 1e-6);
        assert!((nan_settings.hold_gap_sec - 2.5).abs() < 1e-6);
    }

    #[test]
    fn roundtrips_settings_json_and_handles_partial_json_with_bom() {
        let dir = std::env::temp_dir().join(format!("luckymatch_settings_test_{}", std::process::id()));
        let path = dir.join("nested").join("settings.json");

        let original = DesktopSettings {
            overlay_opacity: 0.72,
            full_opacity: 0.95,
            overlay_prev_lines: 2,
            overlay_next_lines: 3,
            font_scale: FONT_SCALE_LARGE,
            show_background_vocals: false,
            show_instrumental_dots: false,
            auto_hide_overlay_controls: true,
            hide_overlay_badges: true,
            dynamic_accent: false,
            default_source: CaptureSource::Mic,
            auto_sync_on_launch: false,
            preferred_lyrics_provider: Some(LyricsSource::SpicyLyrics),
            hold_gap_sec: 3.5,
        };

        original.save_to_path(&path).expect("save settings");
        let loaded = DesktopSettings::load_from_path(&path);
        assert_eq!(loaded, original);

        // Partial JSON with UTF-8 BOM + out-of-range value should merge defaults & clamp.
        let partial_path = dir.join("partial.json");
        std::fs::write(
            &partial_path,
            "\u{FEFF}{\"overlay_opacity\": 0.1, \"default_source\": \"Mic\", \"hold_gap_sec\": 0.5}",
        )
        .unwrap();
        let partial = DesktopSettings::load_from_path(&partial_path);
        assert!((partial.overlay_opacity - OVERLAY_OPACITY_MIN).abs() < 1e-6);
        assert_eq!(partial.default_source, CaptureSource::Mic);
        assert!((partial.hold_gap_sec - HOLD_GAP_MIN_SEC).abs() < 1e-6);
        assert!(partial.show_background_vocals);
        assert_eq!(partial.overlay_next_lines, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolves_dev_vs_appdata_paths() {
        let appdata = Some(PathBuf::from(r"C:\Users\Test\AppData\Roaming\LuckyMatch"));
        assert_eq!(
            resolve_settings_path(true, appdata.clone()),
            PathBuf::from("settings.json")
        );
        assert_eq!(
            resolve_writable_config_path(true, appdata.clone()),
            PathBuf::from("config.json")
        );
        assert_eq!(
            resolve_settings_path(false, appdata.clone()),
            PathBuf::from(r"C:\Users\Test\AppData\Roaming\LuckyMatch\settings.json")
        );
        assert_eq!(
            resolve_writable_config_path(false, appdata),
            PathBuf::from(r"C:\Users\Test\AppData\Roaming\LuckyMatch\config.json")
        );
        assert_eq!(
            resolve_settings_path(false, None),
            PathBuf::from("settings.json")
        );
    }

    #[test]
    fn overlay_window_height_scales_with_lines_and_font() {
        let base = DesktopSettings::default();
        assert!((base.overlay_window_height() - 250.0).abs() < 1e-3);

        let expanded = DesktopSettings {
            overlay_prev_lines: 2,
            overlay_next_lines: 3,
            font_scale: FONT_SCALE_LARGE,
            ..Default::default()
        };
        assert!(expanded.overlay_window_height() > base.overlay_window_height());
        assert!(expanded.overlay_window_height() <= 520.0);
    }

    #[test]
    fn saving_credentials_preserves_existing_custom_dirs_in_config_json() {
        let dir = std::env::temp_dir().join(format!(
            "luckymatch_preserve_dirs_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");

        // Pre-existing config.json with manually configured cacheDir and customLyricsDir.
        let initial = LuckyMatchConfig {
            spotify_client_id: Some("old_id".to_string()),
            spotify_client_secret: Some("old_sec".to_string()),
            spicy_lyrics_api_key: None,
            cache_dir: Some(PathBuf::from(r"D:\CustomCache\lyrics")),
            custom_lyrics_dir: Some(PathBuf::from(r"D:\CustomLyrics")),
        };
        initial.save(&cfg_path).expect("save initial config");

        // Save new credentials with None dirs (simulating Settings Save Keys).
        let updated_creds = LuckyMatchConfig {
            spotify_client_id: Some("new_id".to_string()),
            spotify_client_secret: Some("new_sec".to_string()),
            spicy_lyrics_api_key: Some("new_spicy".to_string()),
            cache_dir: None,
            custom_lyrics_dir: None,
        };
        save_desktop_credentials_to_path(&cfg_path, &updated_creds, None, None)
            .expect("save updated credentials");

        let reloaded = LuckyMatchConfig::load(Some(&cfg_path));
        assert_eq!(reloaded.spotify_client_id.as_deref(), Some("new_id"));
        assert_eq!(reloaded.spotify_client_secret.as_deref(), Some("new_sec"));
        assert_eq!(reloaded.spicy_lyrics_api_key.as_deref(), Some("new_spicy"));
        assert_eq!(
            reloaded.cache_dir,
            Some(PathBuf::from(r"D:\CustomCache\lyrics"))
        );
        assert_eq!(
            reloaded.custom_lyrics_dir,
            Some(PathBuf::from(r"D:\CustomLyrics"))
        );

        // Fresh config.json with no pre-existing dirs omits them unless fallback dirs are provided.
        let fresh_path = dir.join("fresh_config.json");
        save_desktop_credentials_to_path(&fresh_path, &updated_creds, None, None)
            .expect("save fresh credentials");
        let fresh_raw = std::fs::read_to_string(&fresh_path).unwrap();
        assert!(!fresh_raw.contains("cacheDir"));
        assert!(!fresh_raw.contains("customLyricsDir"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
