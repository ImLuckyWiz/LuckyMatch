pub mod audio;
pub mod config;
pub mod error;
pub mod lyrics;
pub mod metadata;
pub mod recognition;
pub mod sync;
pub mod updater;

use std::time::{Duration, Instant};

use tokio::sync::mpsc;

pub use config::LuckyMatchConfig;
pub use error::CoreError;
pub use lyrics::{
    fetch_lyrics, fetch_lyrics_for_provider, fetch_lyrics_fresh, fetch_lyrics_streaming,
    fetch_lyrics_streaming_all, fetch_lyrics_streaming_all_fresh, fetch_lyrics_streaming_fresh,
    populate_romanization, refresh_lyrics_for_provider, romanize_line, LyricsDocument, LyricsKind,
    LyricsLine, LyricsQuery, LyricsResult, LyricsSource, Syllable, VocalTrack,
};
pub use metadata::{SpotifyResolver, SpotifyTrackInfo};
pub use recognition::{recognize_pcm_16khz, RecognitionMatch};
pub use sync::{
    compute_song_end_trigger_sec, evaluate_lyrics, evaluate_lyrics_with_config, ActiveGap,
    GapConfig, GapKind, PlaybackClock, SyllableProgress, SyncSnapshot, DEFAULT_MIN_GAP_SEC,
    GAP_CUE_SEC, GAP_LEAD_IN_SEC, GAP_WARNING_SEC, SONG_END_DURATION_BUFFER_SEC,
    SONG_END_LYRICS_BUFFER_SEC,
};
pub use updater::{
    check_latest_release, download_asset_to_file, is_newer_version, ReleaseAsset, ReleaseInfo,
    UpdateCheckResult,
};

/// Combined result of audio recognition, optional Spotify metadata resolution, and anchored clock.
#[derive(Debug, Clone)]
pub struct RecognizedTrack {
    pub recognition: RecognitionMatch,
    pub spotify: Option<SpotifyTrackInfo>,
    pub clock: PlaybackClock,
}

impl RecognizedTrack {
    /// Collect deduplicated alternate Spotify Track IDs excluding the primary `recognition.spotify_track_id`.
    pub fn alternate_spotify_ids(&self) -> Vec<String> {
        let primary = self
            .recognition
            .spotify_track_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut alts = Vec::new();
        if let Some(sp) = &self.spotify {
            let sp_id = sp.track_id.trim();
            if !sp_id.is_empty() && primary != Some(sp_id) {
                alts.push(sp_id.to_string());
            }
            for alt in &sp.alternate_track_ids {
                let id = alt.trim();
                if !id.is_empty()
                    && primary != Some(id)
                    && !alts.iter().any(|existing| existing == id)
                {
                    alts.push(id.to_string());
                }
            }
        }
        alts
    }

    /// Build a `LyricsQuery` from this recognized track, including alternate Spotify Track IDs.
    pub fn to_lyrics_query(&self) -> LyricsQuery {
        LyricsQuery {
            title: self.recognition.title.clone(),
            artist: self.recognition.artist.clone(),
            spotify_track_id: self.recognition.spotify_track_id.clone(),
            alternate_spotify_ids: self.alternate_spotify_ids(),
            isrc: self.recognition.isrc.clone(),
            duration_ms: self.spotify.as_ref().map(|s| s.duration_ms).filter(|&d| d > 0),
        }
    }
}

/// High-level portable facade for song recognition, metadata resolution, and lyrics fetching.
#[derive(Clone)]
pub struct LuckyMatchEngine {
    config: LuckyMatchConfig,
    client: reqwest::Client,
    spotify: SpotifyResolver,
}

impl LuckyMatchEngine {
    pub fn new(config: LuckyMatchConfig) -> Result<Self, CoreError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| CoreError::Http(format!("failed to build HTTP client: {e}")))?;

        let spotify = SpotifyResolver::new(
            client.clone(),
            config.spotify_client_id.clone(),
            config.spotify_client_secret.clone(),
        );

        Ok(Self {
            config,
            client,
            spotify,
        })
    }

    pub fn config(&self) -> &LuckyMatchConfig {
        &self.config
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.client
    }

    /// Fetch raw bytes from an HTTP(S) URL (e.g., album artwork).
    pub async fn fetch_bytes(&self, url: &str) -> Result<Vec<u8>, CoreError> {
        let resp = self
            .client
            .get(url)
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .map_err(|e| CoreError::Http(format!("GET {url} failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(CoreError::Http(format!(
                "GET {url} returned HTTP {}",
                resp.status()
            )));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| CoreError::Http(format!("reading body from {url} failed: {e}")))?;
        Ok(bytes.to_vec())
    }

    /// Recognize a song from arbitrary interleaved `i16` PCM audio anchored at `capture_start`.
    pub async fn recognize_pcm_i16(
        &self,
        samples: &[i16],
        sample_rate: u32,
        channels: u16,
        capture_start: Instant,
    ) -> Result<Option<RecognizedTrack>, CoreError> {
        let mono_16khz = audio::to_mono_16khz_i16_from_i16(samples, sample_rate, channels);
        self.recognize_mono_16khz(mono_16khz, capture_start).await
    }

    /// Recognize a song from arbitrary interleaved `f32` PCM audio anchored at `capture_start`.
    pub async fn recognize_pcm_f32(
        &self,
        samples: &[f32],
        sample_rate: u32,
        channels: u16,
        capture_start: Instant,
    ) -> Result<Option<RecognizedTrack>, CoreError> {
        let mono_16khz = audio::to_mono_16khz_i16_from_f32(samples, sample_rate, channels);
        self.recognize_mono_16khz(mono_16khz, capture_start).await
    }

    async fn recognize_mono_16khz(
        &self,
        mono_16khz: Vec<i16>,
        capture_start: Instant,
    ) -> Result<Option<RecognizedTrack>, CoreError> {
        let Some(mut recognition) = recognize_pcm_16khz(&self.client, mono_16khz).await? else {
            return Ok(None);
        };

        let spotify = match self
            .spotify
            .resolve(
                recognition.isrc.as_deref(),
                &recognition.title,
                &recognition.artist,
            )
            .await
        {
            Ok(info) => info,
            Err(err) => {
                tracing::warn!("Spotify track lookup skipped/failed: {err}");
                None
            }
        };

        if recognition.spotify_track_id.is_none() {
            if let Some(sp) = &spotify {
                recognition.spotify_track_id = Some(sp.track_id.clone());
            }
        }
        if recognition.album_art.is_none() {
            if let Some(sp) = &spotify {
                recognition.album_art = sp.album_art.clone();
            }
        }

        let clock = PlaybackClock::new(
            recognition.offset_sec,
            recognition.timeskew,
            capture_start,
        );

        Ok(Some(RecognizedTrack {
            recognition,
            spotify,
            clock,
        }))
    }

    /// Stream lyrics from the 6-tier priority waterfall (strictly improving results only).
    pub fn fetch_lyrics_streaming(
        &self,
        query: LyricsQuery,
    ) -> mpsc::UnboundedReceiver<LyricsResult> {
        fetch_lyrics_streaming(self.client.clone(), self.config.clone(), query)
    }

    /// Stream every non-empty lyrics candidate discovered by the waterfall so callers can
    /// populate a per-track provider map while picking the highest `quality_score()` in Auto mode.
    pub fn fetch_lyrics_streaming_all(
        &self,
        query: LyricsQuery,
    ) -> mpsc::UnboundedReceiver<LyricsResult> {
        fetch_lyrics_streaming_all(self.client.clone(), self.config.clone(), query)
    }

    /// Stream every non-empty live lyrics candidate bypassing the local disk cache.
    pub fn fetch_lyrics_streaming_all_fresh(
        &self,
        query: LyricsQuery,
    ) -> mpsc::UnboundedReceiver<LyricsResult> {
        fetch_lyrics_streaming_all_fresh(self.client.clone(), self.config.clone(), query)
    }

    /// Fetch the best available lyrics document from the 6-tier waterfall.
    pub async fn fetch_lyrics(&self, query: &LyricsQuery) -> Option<LyricsResult> {
        fetch_lyrics(&self.client, &self.config, query).await
    }

    /// Fetch the best available live lyrics document bypassing the local disk cache (and updating cache).
    pub async fn fetch_lyrics_fresh(&self, query: &LyricsQuery) -> Option<LyricsResult> {
        fetch_lyrics_fresh(&self.client, &self.config, query).await
    }

    /// Fetch lyrics directly from a specific provider, bypassing `best_score` short-circuits
    /// and disk cache overrides. For `SpicyLyrics` and `Amll`, still tries `spotify_track_id`
    /// followed by `alternate_spotify_ids` preferring `Syllable`.
    pub async fn fetch_lyrics_for_provider(
        &self,
        query: &LyricsQuery,
        source: LyricsSource,
    ) -> Option<LyricsResult> {
        fetch_lyrics_for_provider(&self.client, &self.config, query, source).await
    }

    /// Force-fetch lyrics from a specific provider live and update the local disk cache.
    pub async fn refresh_lyrics_for_provider(
        &self,
        query: &LyricsQuery,
        source: LyricsSource,
    ) -> Option<LyricsResult> {
        refresh_lyrics_for_provider(&self.client, &self.config, query, source).await
    }
}
