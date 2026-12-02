use std::path::PathBuf;
use std::time::Instant;

use luckymatch_core::lyrics::{lrc::parse_lrc, ttml::parse_ttml, yrc::parse_yrc};
use luckymatch_core::{
    evaluate_lyrics, evaluate_lyrics_with_config, populate_romanization, ActiveGap, CoreError,
    GapConfig, GapKind, LuckyMatchConfig, LuckyMatchEngine, LyricsDocument, LyricsKind,
    LyricsLine, LyricsQuery, LyricsResult, LyricsSource, RecognitionMatch, SpotifyTrackInfo,
    Syllable, SyllableProgress, SyncSnapshot, VocalTrack,
};

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    #[error("Invalid audio: {detail}")]
    InvalidAudio { detail: String },
    #[error("Rate limited by Shazam")]
    RateLimited,
    #[error("Network error: {detail}")]
    Network { detail: String },
    #[error("Internal error: {detail}")]
    Internal { detail: String },
}

impl From<CoreError> for FfiError {
    fn from(err: CoreError) -> Self {
        match err {
            CoreError::InvalidAudio(detail) => FfiError::InvalidAudio { detail },
            CoreError::RateLimited => FfiError::RateLimited,
            CoreError::Http(detail) | CoreError::SpotifyAuth(detail) => {
                FfiError::Network { detail }
            }
            other => FfiError::Internal {
                detail: other.to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiConfig {
    pub spotify_client_id: Option<String>,
    pub spotify_client_secret: Option<String>,
    pub spicy_lyrics_api_key: Option<String>,
    pub cache_dir: Option<String>,
    pub custom_lyrics_dir: Option<String>,
}

impl From<FfiConfig> for LuckyMatchConfig {
    fn from(c: FfiConfig) -> Self {
        Self {
            spotify_client_id: c.spotify_client_id.filter(|s| !s.trim().is_empty()),
            spotify_client_secret: c.spotify_client_secret.filter(|s| !s.trim().is_empty()),
            spicy_lyrics_api_key: c.spicy_lyrics_api_key.filter(|s| !s.trim().is_empty()),
            cache_dir: c.cache_dir.filter(|s| !s.trim().is_empty()).map(PathBuf::from),
            custom_lyrics_dir: c
                .custom_lyrics_dir
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRecognizedTrack {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub album_art: Option<String>,
    pub isrc: Option<String>,
    pub apple_id: Option<String>,
    pub spotify_track_id: Option<String>,
    pub alternate_spotify_ids: Vec<String>,
    pub duration_ms: Option<u64>,
    pub offset_sec: f64,
    pub timeskew: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiLyricsKind {
    Syllable,
    Line,
    Static,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiLyricsSource {
    Custom,
    Cache,
    SpicyLyrics,
    Amll,
    NetEase,
    LrcLib,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSyllable {
    pub text: String,
    pub transliterated_text: Option<String>,
    pub start_time: f64,
    pub end_time: f64,
    pub is_part_of_word: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiVocalTrack {
    pub start_time: f64,
    pub end_time: f64,
    pub syllables: Vec<FfiSyllable>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiLyricsLine {
    pub start_time: f64,
    pub end_time: f64,
    pub opposite_aligned: bool,
    pub lead: FfiVocalTrack,
    pub background: Vec<FfiVocalTrack>,
    pub text: String,
    pub transliterated_text: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiLyricsDocument {
    pub kind: FfiLyricsKind,
    pub lines: Vec<FfiLyricsLine>,
    pub song_writers: Vec<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiLyricsResult {
    pub document: FfiLyricsDocument,
    pub source: FfiLyricsSource,
    pub from_cache: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSyllableProgress {
    pub text: String,
    pub transliterated_text: Option<String>,
    pub progress: f64,
    pub is_part_of_word: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiGapKind {
    Intro,
    Interlude,
}

#[derive(Debug, Clone, Copy, uniffi::Record)]
pub struct FfiGapConfig {
    pub min_gap_sec: f64,
    pub show_intro: bool,
    pub lead_in_sec: f64,
}

#[derive(Debug, Clone, Copy, uniffi::Record)]
pub struct FfiActiveGap {
    pub kind: FfiGapKind,
    pub start_sec: f64,
    pub end_sec: f64,
    pub raw_duration_sec: f64,
    pub progress: f64,
    pub remaining_sec: f64,
    pub next_line_index: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSyncSnapshot {
    pub position_sec: f64,
    pub active_index: Option<u32>,
    pub focus_index: Option<u32>,
    pub in_instrumental_gap: bool,
    pub gap: Option<FfiActiveGap>,
    pub after_last_line: bool,
    pub lead_syllables: Vec<FfiSyllableProgress>,
    pub background_lines: Vec<Vec<FfiSyllableProgress>>,
}

#[derive(uniffi::Object)]
pub struct LuckyMatchClient {
    engine: LuckyMatchEngine,
}

#[uniffi::export(async_runtime = "tokio")]
impl LuckyMatchClient {
    #[uniffi::constructor]
    pub fn new(config: FfiConfig) -> Result<Self, FfiError> {
        let engine = LuckyMatchEngine::new(config.into())?;
        Ok(Self { engine })
    }

    /// Recognize a song from interleaved `i16` PCM frames captured on the host platform.
    ///
    /// On Android, record `captureStartMs = SystemClock.elapsedRealtime()` right when audio
    /// capture starts; compute live playback position as:
    /// `offsetSec + ((nowMs - captureStartMs) / 1000.0) * (1.0 + timeskew) + manualOffsetSec`.
    pub async fn recognize_pcm_i16(
        &self,
        samples: Vec<i16>,
        sample_rate: u32,
        channels: u16,
    ) -> Result<Option<FfiRecognizedTrack>, FfiError> {
        let res = self
            .engine
            .recognize_pcm_i16(&samples, sample_rate, channels, Instant::now())
            .await?;

        Ok(res.map(|track| {
            let alternate_spotify_ids = track.alternate_spotify_ids();
            let duration_ms = track
                .spotify
                .as_ref()
                .map(|sp: &SpotifyTrackInfo| sp.duration_ms)
                .filter(|&d| d > 0);
            let RecognitionMatch {
                title,
                artist,
                album,
                album_art,
                isrc,
                apple_id,
                spotify_track_id,
                offset_sec,
                timeskew,
                ..
            } = track.recognition;
            FfiRecognizedTrack {
                title,
                artist,
                album,
                album_art,
                isrc,
                apple_id,
                spotify_track_id,
                alternate_spotify_ids,
                duration_ms,
                offset_sec,
                timeskew,
            }
        }))
    }

    pub async fn fetch_lyrics(
        &self,
        title: String,
        artist: String,
        spotify_track_id: Option<String>,
        alternate_spotify_ids: Vec<String>,
        isrc: Option<String>,
        duration_ms: Option<u64>,
    ) -> Option<FfiLyricsResult> {
        let query = LyricsQuery {
            title,
            artist,
            spotify_track_id,
            alternate_spotify_ids,
            isrc,
            duration_ms,
        };
        self.engine.fetch_lyrics(&query).await.map(Into::into)
    }

    pub async fn fetch_lyrics_from_source(
        &self,
        title: String,
        artist: String,
        spotify_track_id: Option<String>,
        alternate_spotify_ids: Vec<String>,
        isrc: Option<String>,
        duration_ms: Option<u64>,
        source: FfiLyricsSource,
    ) -> Option<FfiLyricsResult> {
        let query = LyricsQuery {
            title,
            artist,
            spotify_track_id,
            alternate_spotify_ids,
            isrc,
            duration_ms,
        };
        self.engine
            .fetch_lyrics_for_provider(&query, source.into())
            .await
            .map(Into::into)
    }

    pub async fn refresh_lyrics(
        &self,
        title: String,
        artist: String,
        spotify_track_id: Option<String>,
        alternate_spotify_ids: Vec<String>,
        isrc: Option<String>,
        duration_ms: Option<u64>,
    ) -> Option<FfiLyricsResult> {
        let query = LyricsQuery {
            title,
            artist,
            spotify_track_id,
            alternate_spotify_ids,
            isrc,
            duration_ms,
        };
        self.engine.fetch_lyrics_fresh(&query).await.map(Into::into)
    }

    pub async fn refresh_lyrics_from_source(
        &self,
        title: String,
        artist: String,
        spotify_track_id: Option<String>,
        alternate_spotify_ids: Vec<String>,
        isrc: Option<String>,
        duration_ms: Option<u64>,
        source: FfiLyricsSource,
    ) -> Option<FfiLyricsResult> {
        let query = LyricsQuery {
            title,
            artist,
            spotify_track_id,
            alternate_spotify_ids,
            isrc,
            duration_ms,
        };
        self.engine
            .refresh_lyrics_for_provider(&query, source.into())
            .await
            .map(Into::into)
    }

    pub fn evaluate_sync(
        &self,
        doc: &FfiLyricsDocument,
        position_sec: f64,
        hold_gap_sec: f64,
    ) -> FfiSyncSnapshot {
        let core_doc: LyricsDocument = doc.clone().into();
        evaluate_lyrics(&core_doc, position_sec, hold_gap_sec).into()
    }

    pub fn evaluate_sync_with_config(
        &self,
        doc: &FfiLyricsDocument,
        position_sec: f64,
        gap_config: FfiGapConfig,
    ) -> FfiSyncSnapshot {
        let core_doc: LyricsDocument = doc.clone().into();
        evaluate_lyrics_with_config(&core_doc, position_sec, gap_config.into()).into()
    }

    pub fn parse_lyrics(
        &self,
        format: String,
        content: String,
        duration_ms: Option<u64>,
    ) -> Option<FfiLyricsDocument> {
        let mut doc = match format.to_ascii_lowercase().as_str() {
            "ttml" => parse_ttml(&content),
            "yrc" => parse_yrc(&content),
            "lrc" => parse_lrc(&content, duration_ms),
            "json" => serde_json::from_str::<serde_json::Value>(&content)
                .ok()
                .and_then(|v| LyricsDocument::from_spicy_or_cache_json(&v)),
            _ => None,
        }?;
        populate_romanization(&mut doc);
        Some(doc.into())
    }
}

impl From<LyricsKind> for FfiLyricsKind {
    fn from(k: LyricsKind) -> Self {
        match k {
            LyricsKind::Syllable => FfiLyricsKind::Syllable,
            LyricsKind::Line => FfiLyricsKind::Line,
            LyricsKind::Static => FfiLyricsKind::Static,
        }
    }
}

impl From<FfiLyricsKind> for LyricsKind {
    fn from(k: FfiLyricsKind) -> Self {
        match k {
            FfiLyricsKind::Syllable => LyricsKind::Syllable,
            FfiLyricsKind::Line => LyricsKind::Line,
            FfiLyricsKind::Static => LyricsKind::Static,
        }
    }
}

impl From<LyricsSource> for FfiLyricsSource {
    fn from(s: LyricsSource) -> Self {
        match s {
            LyricsSource::Custom => FfiLyricsSource::Custom,
            LyricsSource::Cache => FfiLyricsSource::Cache,
            LyricsSource::SpicyLyrics => FfiLyricsSource::SpicyLyrics,
            LyricsSource::Amll => FfiLyricsSource::Amll,
            LyricsSource::NetEase => FfiLyricsSource::NetEase,
            LyricsSource::LrcLib => FfiLyricsSource::LrcLib,
        }
    }
}

impl From<FfiLyricsSource> for LyricsSource {
    fn from(s: FfiLyricsSource) -> Self {
        match s {
            FfiLyricsSource::Custom => LyricsSource::Custom,
            FfiLyricsSource::Cache => LyricsSource::Cache,
            FfiLyricsSource::SpicyLyrics => LyricsSource::SpicyLyrics,
            FfiLyricsSource::Amll => LyricsSource::Amll,
            FfiLyricsSource::NetEase => LyricsSource::NetEase,
            FfiLyricsSource::LrcLib => LyricsSource::LrcLib,
        }
    }
}

impl From<Syllable> for FfiSyllable {
    fn from(s: Syllable) -> Self {
        Self {
            text: s.text,
            transliterated_text: s.transliterated_text,
            start_time: s.start_time,
            end_time: s.end_time,
            is_part_of_word: s.is_part_of_word,
        }
    }
}

impl From<FfiSyllable> for Syllable {
    fn from(s: FfiSyllable) -> Self {
        Self {
            text: s.text,
            transliterated_text: s.transliterated_text,
            start_time: s.start_time,
            end_time: s.end_time,
            is_part_of_word: s.is_part_of_word,
        }
    }
}

impl From<VocalTrack> for FfiVocalTrack {
    fn from(v: VocalTrack) -> Self {
        Self {
            start_time: v.start_time,
            end_time: v.end_time,
            syllables: v.syllables.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<FfiVocalTrack> for VocalTrack {
    fn from(v: FfiVocalTrack) -> Self {
        Self {
            start_time: v.start_time,
            end_time: v.end_time,
            syllables: v.syllables.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<LyricsLine> for FfiLyricsLine {
    fn from(l: LyricsLine) -> Self {
        Self {
            start_time: l.start_time,
            end_time: l.end_time,
            opposite_aligned: l.opposite_aligned,
            lead: l.lead.into(),
            background: l.background.into_iter().map(Into::into).collect(),
            text: l.text,
            transliterated_text: l.transliterated_text,
        }
    }
}

impl From<FfiLyricsLine> for LyricsLine {
    fn from(l: FfiLyricsLine) -> Self {
        Self {
            start_time: l.start_time,
            end_time: l.end_time,
            opposite_aligned: l.opposite_aligned,
            lead: l.lead.into(),
            background: l.background.into_iter().map(Into::into).collect(),
            text: l.text,
            transliterated_text: l.transliterated_text,
        }
    }
}

impl From<LyricsDocument> for FfiLyricsDocument {
    fn from(d: LyricsDocument) -> Self {
        Self {
            kind: d.kind.into(),
            lines: d.lines.into_iter().map(Into::into).collect(),
            song_writers: d.song_writers,
        }
    }
}

impl From<FfiLyricsDocument> for LyricsDocument {
    fn from(d: FfiLyricsDocument) -> Self {
        Self {
            kind: d.kind.into(),
            lines: d.lines.into_iter().map(Into::into).collect(),
            song_writers: d.song_writers,
        }
    }
}

impl From<LyricsResult> for FfiLyricsResult {
    fn from(r: LyricsResult) -> Self {
        Self {
            document: r.document.into(),
            source: r.source.into(),
            from_cache: r.from_cache,
        }
    }
}

impl From<SyllableProgress> for FfiSyllableProgress {
    fn from(p: SyllableProgress) -> Self {
        Self {
            text: p.text,
            transliterated_text: p.transliterated_text,
            progress: p.progress,
            is_part_of_word: p.is_part_of_word,
        }
    }
}

impl From<GapKind> for FfiGapKind {
    fn from(k: GapKind) -> Self {
        match k {
            GapKind::Intro => FfiGapKind::Intro,
            GapKind::Interlude => FfiGapKind::Interlude,
        }
    }
}

impl From<FfiGapConfig> for GapConfig {
    fn from(c: FfiGapConfig) -> Self {
        Self {
            min_gap_sec: c.min_gap_sec,
            show_intro: c.show_intro,
            lead_in_sec: c.lead_in_sec,
        }
    }
}

impl From<ActiveGap> for FfiActiveGap {
    fn from(g: ActiveGap) -> Self {
        Self {
            kind: g.kind.into(),
            start_sec: g.start_sec,
            end_sec: g.end_sec,
            raw_duration_sec: g.raw_duration_sec,
            progress: g.progress,
            remaining_sec: g.remaining_sec,
            next_line_index: u32::try_from(g.next_line_index).unwrap_or(0),
        }
    }
}

impl From<SyncSnapshot> for FfiSyncSnapshot {
    fn from(s: SyncSnapshot) -> Self {
        Self {
            position_sec: s.position_sec,
            active_index: s.active_index.and_then(|i| u32::try_from(i).ok()),
            focus_index: s.focus_index.and_then(|i| u32::try_from(i).ok()),
            in_instrumental_gap: s.in_instrumental_gap,
            gap: s.gap.map(Into::into),
            after_last_line: s.after_last_line,
            lead_syllables: s.lead_syllables.into_iter().map(Into::into).collect(),
            background_lines: s
                .background_lines
                .into_iter()
                .map(|line| line.into_iter().map(Into::into).collect())
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_evaluates_sync_via_ffi_surface() {
        let client = LuckyMatchClient::new(FfiConfig {
            spotify_client_id: None,
            spotify_client_secret: None,
            spicy_lyrics_api_key: None,
            cache_dir: None,
            custom_lyrics_dir: None,
        })
        .expect("client init");

        let doc = client
            .parse_lyrics(
                "lrc".to_string(),
                "[00:05.00]First line\n[00:10.00]Second line".to_string(),
                Some(20_000),
            )
            .expect("lrc parse");
        assert_eq!(doc.kind, FfiLyricsKind::Line);
        assert_eq!(doc.lines.len(), 2);

        let snap = client.evaluate_sync(&doc, 7.5, 2.5);
        assert_eq!(snap.active_index, Some(0));
        assert!(!snap.in_instrumental_gap);
        assert!((snap.lead_syllables[0].progress - 0.5).abs() < 1e-6);

        let gap_cfg = FfiGapConfig {
            min_gap_sec: 4.0,
            show_intro: true,
            lead_in_sec: 0.5,
        };
        let intro = client.evaluate_sync_with_config(&doc, 2.5, gap_cfg);
        let ig = intro.gap.expect("intro gap");
        assert_eq!(ig.kind, FfiGapKind::Intro);
        assert_eq!(ig.next_line_index, 0);
        assert!((ig.progress - 0.5).abs() < 1e-6);

        let outro = client.evaluate_sync_with_config(&doc, 18.0, gap_cfg);
        assert!(outro.gap.is_none());
        assert!(outro.after_last_line);
    }

    #[tokio::test]
    async fn fetches_lyrics_from_specific_source_via_ffi() {
        let dir = std::env::temp_dir().join(format!("luckymatch_ffi_src_{}", std::process::id()));
        let custom_dir = dir.join("custom");
        let cache_dir = dir.join("cache");
        std::fs::create_dir_all(&custom_dir).unwrap();
        std::fs::create_dir_all(&cache_dir).unwrap();
        std::fs::write(custom_dir.join("sp123.lrc"), "[00:02.00]Custom FFI line\n").unwrap();

        let client = LuckyMatchClient::new(FfiConfig {
            spotify_client_id: None,
            spotify_client_secret: None,
            spicy_lyrics_api_key: None,
            cache_dir: Some(cache_dir.to_string_lossy().into_owned()),
            custom_lyrics_dir: Some(custom_dir.to_string_lossy().into_owned()),
        })
        .expect("client init");

        let custom = client
            .fetch_lyrics_from_source(
                "Title".into(),
                "Artist".into(),
                Some("sp123".into()),
                vec!["alt1".into()],
                None,
                Some(20_000),
                FfiLyricsSource::Custom,
            )
            .await
            .expect("custom lyrics");
        assert_eq!(custom.source, FfiLyricsSource::Custom);
        assert!(!custom.from_cache);
        assert_eq!(custom.document.lines[0].text, "Custom FFI line");

        let missing_cache = client
            .fetch_lyrics_from_source(
                "Title".into(),
                "Artist".into(),
                Some("sp123".into()),
                vec!["alt1".into()],
                None,
                Some(20_000),
                FfiLyricsSource::Cache,
            )
            .await;
        assert!(missing_cache.is_none());

        // Write a cache file with "Source": "SpicyLyrics" and verify FFI returns source=SpicyLyrics, from_cache=true.
        std::fs::write(
            cache_dir.join("sp_cached.json"),
            r#"{"Type":"Line","Source":"SpicyLyrics","Content":[{"Type":"Line","StartTime":1.0,"EndTime":3.0,"Text":"Cached spicy"}]}"#,
        )
        .unwrap();
        let cached_spicy = client
            .fetch_lyrics_from_source(
                "Title".into(),
                "Artist".into(),
                Some("sp_cached".into()),
                vec![],
                None,
                Some(20_000),
                FfiLyricsSource::Cache,
            )
            .await
            .expect("cached spicy");
        assert_eq!(cached_spicy.source, FfiLyricsSource::SpicyLyrics);
        assert!(cached_spicy.from_cache);

        // Legacy cache file without "Source" falls back to FfiLyricsSource::Cache with from_cache=true.
        std::fs::write(
            cache_dir.join("sp_legacy.json"),
            r#"{"Type":"Line","Content":[{"Type":"Line","StartTime":1.0,"EndTime":3.0,"Text":"Legacy cached"}]}"#,
        )
        .unwrap();
        let cached_legacy = client
            .fetch_lyrics_from_source(
                "Title".into(),
                "Artist".into(),
                Some("sp_legacy".into()),
                vec![],
                None,
                Some(20_000),
                FfiLyricsSource::Cache,
            )
            .await
            .expect("cached legacy");
        assert_eq!(cached_legacy.source, FfiLyricsSource::Cache);
        assert!(cached_legacy.from_cache);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn romanizes_japanese_and_korean_lyrics_via_ffi_surface() {
        let client = LuckyMatchClient::new(FfiConfig {
            spotify_client_id: None,
            spotify_client_secret: None,
            spicy_lyrics_api_key: None,
            cache_dir: None,
            custom_lyrics_dir: None,
        })
        .expect("client init");

        let lrc_doc = client
            .parse_lyrics(
                "lrc".to_string(),
                "[00:02.00]夜に駆ける\n[00:06.00]사랑해".to_string(),
                Some(12_000),
            )
            .expect("lrc parse");
        assert_eq!(
            lrc_doc.lines[0].transliterated_text.as_deref(),
            Some("yoru ni kakeru")
        );
        assert_eq!(
            lrc_doc.lines[1].transliterated_text.as_deref(),
            Some("saranghae")
        );

        let gap_cfg = FfiGapConfig {
            min_gap_sec: 4.0,
            show_intro: true,
            lead_in_sec: 0.5,
        };
        let snap = client.evaluate_sync_with_config(&lrc_doc, 3.0, gap_cfg);
        assert_eq!(
            snap.lead_syllables[0].transliterated_text.as_deref(),
            Some("yoru ni kakeru")
        );
    }
}
