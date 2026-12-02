use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::config::LuckyMatchConfig;
use crate::lyrics::cache::{cache_key_for_query, check_custom_lyrics, load_cache, save_cache};
use crate::lyrics::lrc::parse_lrc;
use crate::lyrics::model::{
    extract_spicy_duration_ms, LyricsDocument, LyricsKind, LyricsResult, LyricsSource,
};
use crate::lyrics::normalize::{clean_title, primary_artist};
use crate::lyrics::romanize::populate_romanization;
use crate::lyrics::ttml::{parse_ttml, parse_ttml_duration_ms};
use crate::lyrics::yrc::parse_yrc;

const FAST_TIMEOUT: Duration = Duration::from_millis(3500);
const SPICY_TIMEOUT: Duration = Duration::from_secs(35);
const SPICY_HEAD_START: Duration = Duration::from_millis(2200);

const DEFAULT_SPICY_BASE_URL: &str = "https://api.spicylyrics.org";
const DEFAULT_AMLL_BASE_URL: &str =
    "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/spotify-lyrics";
const DEFAULT_NETEASE_BASE_URL: &str = "https://music.163.com";
const DEFAULT_LRCLIB_BASE_URL: &str = "https://lrclib.net";

#[derive(Debug, Clone)]
struct WaterfallEndpoints {
    spicy_base_url: String,
    amll_base_url: String,
    netease_base_url: String,
    lrclib_base_url: String,
    spicy_head_start: Duration,
}

impl Default for WaterfallEndpoints {
    fn default() -> Self {
        Self {
            spicy_base_url: DEFAULT_SPICY_BASE_URL.to_string(),
            amll_base_url: DEFAULT_AMLL_BASE_URL.to_string(),
            netease_base_url: DEFAULT_NETEASE_BASE_URL.to_string(),
            lrclib_base_url: DEFAULT_LRCLIB_BASE_URL.to_string(),
            spicy_head_start: SPICY_HEAD_START,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricsQuery {
    pub title: String,
    pub artist: String,
    pub spotify_track_id: Option<String>,
    #[serde(default)]
    pub alternate_spotify_ids: Vec<String>,
    pub isrc: Option<String>,
    pub duration_ms: Option<u64>,
}

/// Run the 6-tier lyrics priority waterfall and stream strictly improving results as higher-quality tiers arrive.
pub fn fetch_lyrics_streaming(
    client: reqwest::Client,
    config: LuckyMatchConfig,
    query: LyricsQuery,
) -> mpsc::UnboundedReceiver<LyricsResult> {
    let (tx, rx) = mpsc::unbounded_channel();

    tokio::spawn(async move {
        run_waterfall_with_endpoints(
            client,
            config,
            query,
            tx,
            false,
            false,
            WaterfallEndpoints::default(),
        )
        .await;
    });

    rx
}

/// Run the 6-tier lyrics waterfall bypassing the local disk cache and stream strictly improving live results.
pub fn fetch_lyrics_streaming_fresh(
    client: reqwest::Client,
    config: LuckyMatchConfig,
    query: LyricsQuery,
) -> mpsc::UnboundedReceiver<LyricsResult> {
    let (tx, rx) = mpsc::unbounded_channel();

    tokio::spawn(async move {
        run_waterfall_with_endpoints(
            client,
            config,
            query,
            tx,
            false,
            true,
            WaterfallEndpoints::default(),
        )
        .await;
    });

    rx
}

/// Run the 6-tier lyrics priority waterfall and stream every non-empty provider result discovered
/// (even if its `quality_score()` is not higher than an earlier result) so callers can populate
/// a per-track provider map while still letting the UI pick the highest `quality_score()` in Auto mode.
pub fn fetch_lyrics_streaming_all(
    client: reqwest::Client,
    config: LuckyMatchConfig,
    query: LyricsQuery,
) -> mpsc::UnboundedReceiver<LyricsResult> {
    let (tx, rx) = mpsc::unbounded_channel();

    tokio::spawn(async move {
        run_waterfall_with_endpoints(
            client,
            config,
            query,
            tx,
            true,
            false,
            WaterfallEndpoints::default(),
        )
        .await;
    });

    rx
}

/// Run the 6-tier lyrics waterfall bypassing the local disk cache and stream every discovered live provider result.
pub fn fetch_lyrics_streaming_all_fresh(
    client: reqwest::Client,
    config: LuckyMatchConfig,
    query: LyricsQuery,
) -> mpsc::UnboundedReceiver<LyricsResult> {
    let (tx, rx) = mpsc::unbounded_channel();

    tokio::spawn(async move {
        run_waterfall_with_endpoints(
            client,
            config,
            query,
            tx,
            true,
            true,
            WaterfallEndpoints::default(),
        )
        .await;
    });

    rx
}

/// Run the waterfall and return the highest-quality lyrics result available.
pub async fn fetch_lyrics(
    client: &reqwest::Client,
    config: &LuckyMatchConfig,
    query: &LyricsQuery,
) -> Option<LyricsResult> {
    let mut rx = fetch_lyrics_streaming(client.clone(), config.clone(), query.clone());
    let mut best: Option<LyricsResult> = None;
    while let Some(res) = rx.recv().await {
        let score = res.quality_score();
        let is_better = best.as_ref().is_none_or(|b| score > b.quality_score());
        if is_better {
            best = Some(res);
        }
        if score >= 85 {
            break;
        }
    }
    best
}

/// Run the waterfall bypassing disk cache and return the highest-quality live lyrics result (updating disk cache).
pub async fn fetch_lyrics_fresh(
    client: &reqwest::Client,
    config: &LuckyMatchConfig,
    query: &LyricsQuery,
) -> Option<LyricsResult> {
    let mut rx = fetch_lyrics_streaming_fresh(client.clone(), config.clone(), query.clone());
    let mut best: Option<LyricsResult> = None;
    while let Some(res) = rx.recv().await {
        let score = res.quality_score();
        let is_better = best.as_ref().is_none_or(|b| score > b.quality_score());
        if is_better {
            best = Some(res);
        }
        if score >= 85 {
            break;
        }
    }
    best
}

/// Query a specific `LyricsSource` directly, bypassing `best_score` short-circuits and disk cache
/// overrides. For `SpicyLyrics` and `Amll`, still tries the primary `spotify_track_id` followed
/// by `alternate_spotify_ids` preferring a `Syllable` result.
pub async fn fetch_lyrics_for_provider(
    client: &reqwest::Client,
    config: &LuckyMatchConfig,
    query: &LyricsQuery,
    source: LyricsSource,
) -> Option<LyricsResult> {
    fetch_lyrics_for_provider_with_endpoints(
        client,
        config,
        query,
        source,
        false,
        &WaterfallEndpoints::default(),
    )
    .await
}

/// Force-fetch a specific `LyricsSource` live and update the disk cache with the result.
pub async fn refresh_lyrics_for_provider(
    client: &reqwest::Client,
    config: &LuckyMatchConfig,
    query: &LyricsQuery,
    source: LyricsSource,
) -> Option<LyricsResult> {
    fetch_lyrics_for_provider_with_endpoints(
        client,
        config,
        query,
        source,
        true,
        &WaterfallEndpoints::default(),
    )
    .await
}

async fn fetch_lyrics_for_provider_with_endpoints(
    client: &reqwest::Client,
    config: &LuckyMatchConfig,
    query: &LyricsQuery,
    source: LyricsSource,
    save_to_cache: bool,
    endpoints: &WaterfallEndpoints,
) -> Option<LyricsResult> {
    let mut res = match source {
        LyricsSource::Custom => {
            let custom_dir = config.custom_lyrics_dir.as_deref()?;
            let doc = check_custom_lyrics(custom_dir, query)?;
            LyricsResult {
                document: doc,
                source: LyricsSource::Custom,
                duration_ms: None,
                from_cache: false,
            }
        }
        LyricsSource::Cache => {
            let cache_dir = config.cache_dir.as_deref()?;
            let key = cache_key_for_query(query);
            let (doc, cached_source) = load_cache(cache_dir, &key)?;
            LyricsResult {
                document: doc,
                source: cached_source,
                duration_ms: None,
                from_cache: true,
            }
        }
        LyricsSource::SpicyLyrics => {
            let api_key = config
                .spicy_lyrics_api_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let spotify_ids = candidate_spotify_ids(query);
            if spotify_ids.is_empty() {
                return None;
            }
            let (doc, duration_ms) =
                fetch_from_spicy_lyrics_with_alternates(client, endpoints, &spotify_ids, api_key)
                    .await?;
            LyricsResult {
                document: doc,
                source: LyricsSource::SpicyLyrics,
                duration_ms,
                from_cache: false,
            }
        }
        LyricsSource::Amll => {
            let spotify_ids = candidate_spotify_ids(query);
            if spotify_ids.is_empty() {
                return None;
            }
            let (doc, duration_ms) =
                fetch_from_amll_with_alternates(client, endpoints, &spotify_ids).await?;
            LyricsResult {
                document: doc,
                source: LyricsSource::Amll,
                duration_ms,
                from_cache: false,
            }
        }
        LyricsSource::NetEase => {
            let (doc, duration_ms) = fetch_from_netease(client, endpoints, query).await?;
            LyricsResult {
                document: doc,
                source: LyricsSource::NetEase,
                duration_ms,
                from_cache: false,
            }
        }
        LyricsSource::LrcLib => {
            let (doc, duration_ms) = fetch_from_lrclib(client, endpoints, query).await?;
            LyricsResult {
                document: doc,
                source: LyricsSource::LrcLib,
                duration_ms,
                from_cache: false,
            }
        }
    };
    populate_romanization(&mut res.document);
    if save_to_cache
        && matches!(
            res.source,
            LyricsSource::SpicyLyrics
                | LyricsSource::Amll
                | LyricsSource::NetEase
                | LyricsSource::LrcLib
        )
    {
        if let Some(cache_dir) = &config.cache_dir {
            save_cache(
                cache_dir,
                &cache_key_for_query(query),
                &res.document,
                res.source,
            );
        }
    }
    Some(res)
}

fn candidate_spotify_ids(query: &LyricsQuery) -> Vec<String> {
    let mut ids = Vec::new();
    if let Some(primary) = query
        .spotify_track_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        ids.push(primary.to_string());
    }
    for alt in &query.alternate_spotify_ids {
        let trimmed = alt.trim();
        if !trimmed.is_empty() && !ids.iter().any(|existing| existing == trimmed) {
            ids.push(trimmed.to_string());
        }
    }
    ids
}

fn is_better_non_syllable(
    candidate: &LyricsDocument,
    current: &Option<(LyricsDocument, Option<u64>)>,
) -> bool {
    match current {
        None => true,
        Some((existing, _)) => {
            existing.kind == LyricsKind::Static && candidate.kind == LyricsKind::Line
        }
    }
}

async fn run_waterfall_with_endpoints(
    client: reqwest::Client,
    config: LuckyMatchConfig,
    query: LyricsQuery,
    tx: mpsc::UnboundedSender<LyricsResult>,
    emit_all_discovered: bool,
    bypass_cache: bool,
    endpoints: WaterfallEndpoints,
) {
    // 1. Custom local overrides
    if let Some(custom_dir) = &config.custom_lyrics_dir {
        if let Some(mut doc) = check_custom_lyrics(custom_dir, &query) {
            populate_romanization(&mut doc);
            let _ = tx.send(LyricsResult {
                document: doc,
                source: LyricsSource::Custom,
                duration_ms: None,
                from_cache: false,
            });
            return;
        }
    }

    let cache_key = cache_key_for_query(&query);
    let mut best_score: u8 = 0;

    // 2. Local disk cache
    if !bypass_cache {
        if let Some(cache_dir) = &config.cache_dir {
            if let Some((mut cached, cached_source)) = load_cache(cache_dir, &cache_key) {
                populate_romanization(&mut cached);
                let res = LyricsResult {
                    document: cached,
                    source: cached_source,
                    duration_ms: None,
                    from_cache: true,
                };
                let score = res.quality_score();
                best_score = best_score.max(score);
                let _ = tx.send(res);
                if score >= 85 {
                    return;
                }
            }
        }
    }

    let spotify_ids = candidate_spotify_ids(&query);

    // 3. Spicy Lyrics Official API (concurrent with 2.2s head start; tries primary + alternate Spotify IDs)
    let mut spicy_handle = match (
        !spotify_ids.is_empty(),
        config
            .spicy_lyrics_api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) {
        (true, Some(api_key)) => {
            let client_c = client.clone();
            let endpoints_c = endpoints.clone();
            let ids = spotify_ids.clone();
            let key = api_key.to_string();
            Some(tokio::spawn(async move {
                fetch_from_spicy_lyrics_with_alternates(&client_c, &endpoints_c, &ids, &key).await
            }))
        }
        _ => None,
    };

    if let Some(handle) = spicy_handle.as_mut() {
        tokio::select! {
            res = handle => {
                spicy_handle = None;
                if let Ok(Some((mut doc, duration_ms))) = res {
                    populate_romanization(&mut doc);
                    let result = LyricsResult {
                        document: doc,
                        source: LyricsSource::SpicyLyrics,
                        duration_ms,
                        from_cache: false,
                    };
                    let score = result.quality_score();
                    let improved = score > best_score;
                    if improved {
                        if let Some(cache_dir) = &config.cache_dir {
                            save_cache(cache_dir, &cache_key, &result.document, result.source);
                        }
                        best_score = score;
                    }
                    if improved || emit_all_discovered {
                        let _ = tx.send(result);
                    }
                    if best_score >= 90 {
                        return;
                    }
                }
            }
            _ = tokio::time::sleep(endpoints.spicy_head_start) => {}
        }
    }

    // 4. AMLL TTML DB (tries primary + alternate Spotify IDs)
    if !spotify_ids.is_empty() {
        if let Some((mut doc, duration_ms)) =
            fetch_from_amll_with_alternates(&client, &endpoints, &spotify_ids).await
        {
            populate_romanization(&mut doc);
            let result = LyricsResult {
                document: doc,
                source: LyricsSource::Amll,
                duration_ms,
                from_cache: false,
            };
            let score = result.quality_score();
            let improved = score > best_score;
            if improved {
                if let Some(cache_dir) = &config.cache_dir {
                    save_cache(cache_dir, &cache_key, &result.document, result.source);
                }
                best_score = score;
            }
            if improved || emit_all_discovered {
                let _ = tx.send(result);
            }
            if best_score >= 85 {
                return;
            }
        }
    }

    // 5. NetEase Cloud Music (YRC syllable or LRC line) — never cancels pending Spicy Lyrics!
    if let Some((mut doc, duration_ms)) = fetch_from_netease(&client, &endpoints, &query).await {
        populate_romanization(&mut doc);
        let result = LyricsResult {
            document: doc,
            source: LyricsSource::NetEase,
            duration_ms,
            from_cache: false,
        };
        let score = result.quality_score();
        let improved = score > best_score;
        if improved {
            if result.document.kind == LyricsKind::Syllable {
                if let Some(cache_dir) = &config.cache_dir {
                    save_cache(cache_dir, &cache_key, &result.document, result.source);
                }
            }
            best_score = score;
        }
        if improved || emit_all_discovered {
            let _ = tx.send(result);
        }
        // Only skip LRCLIB; still let Spicy Lyrics upgrade if in flight.
    }

    // 6. LRCLIB fallback (only if nothing better has arrived yet)
    if best_score == 0 {
        if let Some((mut doc, duration_ms)) = fetch_from_lrclib(&client, &endpoints, &query).await {
            populate_romanization(&mut doc);
            let result = LyricsResult {
                document: doc,
                source: LyricsSource::LrcLib,
                duration_ms,
                from_cache: false,
            };
            let score = result.quality_score();
            let improved = score > best_score;
            if improved {
                if let Some(cache_dir) = &config.cache_dir {
                    save_cache(cache_dir, &cache_key, &result.document, result.source);
                }
                best_score = score;
            }
            if improved || emit_all_discovered {
                let _ = tx.send(result);
            }
        }
    }

    // Wait for slow Spicy Lyrics task if still running so it can upgrade NetEase/LRCLIB
    // (or populate the provider map when emit_all_discovered is true).
    if best_score < 90 || emit_all_discovered {
        if let Some(handle) = spicy_handle {
            if let Ok(Some((mut doc, duration_ms))) = handle.await {
                populate_romanization(&mut doc);
                let result = LyricsResult {
                    document: doc,
                    source: LyricsSource::SpicyLyrics,
                    duration_ms,
                    from_cache: false,
                };
                let improved = result.quality_score() > best_score;
                if improved {
                    if let Some(cache_dir) = &config.cache_dir {
                        save_cache(cache_dir, &cache_key, &result.document, result.source);
                    }
                }
                if improved || emit_all_discovered {
                    let _ = tx.send(result);
                }
            }
        }
    }
}

async fn fetch_from_spicy_lyrics_with_alternates(
    client: &reqwest::Client,
    endpoints: &WaterfallEndpoints,
    track_ids: &[String],
    api_key: &str,
) -> Option<(LyricsDocument, Option<u64>)> {
    let mut fallback: Option<(LyricsDocument, Option<u64>)> = None;
    for track_id in track_ids {
        if let Some((doc, duration_ms)) =
            fetch_from_spicy_lyrics(client, endpoints, track_id, api_key).await
        {
            if doc.kind == LyricsKind::Syllable {
                return Some((doc, duration_ms));
            }
            if is_better_non_syllable(&doc, &fallback) {
                fallback = Some((doc, duration_ms));
            }
        }
    }
    fallback
}

async fn fetch_from_spicy_lyrics(
    client: &reqwest::Client,
    endpoints: &WaterfallEndpoints,
    track_id: &str,
    api_key: &str,
) -> Option<(LyricsDocument, Option<u64>)> {
    let base = endpoints.spicy_base_url.trim_end_matches('/');
    let url = format!("{base}/v1/lyrics/{}", urlencoding::encode(track_id));
    let resp = client
        .get(&url)
        .timeout(SPICY_TIMEOUT)
        .bearer_auth(api_key)
        .header(reqwest::header::USER_AGENT, "LuckyMatch/0.1")
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let json: Value = resp.json().await.ok()?;
    let body = json.get("Body")?;
    let doc = LyricsDocument::from_spicy_or_cache_json(body)?;
    Some((doc, extract_spicy_duration_ms(body)))
}

async fn fetch_from_amll_with_alternates(
    client: &reqwest::Client,
    endpoints: &WaterfallEndpoints,
    track_ids: &[String],
) -> Option<(LyricsDocument, Option<u64>)> {
    let mut fallback: Option<(LyricsDocument, Option<u64>)> = None;
    for track_id in track_ids {
        if let Some((doc, duration_ms)) = fetch_from_amll(client, endpoints, track_id).await {
            if doc.kind == LyricsKind::Syllable {
                return Some((doc, duration_ms));
            }
            if is_better_non_syllable(&doc, &fallback) {
                fallback = Some((doc, duration_ms));
            }
        }
    }
    fallback
}

async fn fetch_from_amll(
    client: &reqwest::Client,
    endpoints: &WaterfallEndpoints,
    track_id: &str,
) -> Option<(LyricsDocument, Option<u64>)> {
    let base = endpoints.amll_base_url.trim_end_matches('/');
    let url = format!("{base}/{}.ttml", urlencoding::encode(track_id));
    let resp = client.get(&url).timeout(FAST_TIMEOUT).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let text = resp.text().await.ok()?;
    let doc = parse_ttml(&text)?;
    Some((doc, parse_ttml_duration_ms(&text)))
}

async fn fetch_from_netease(
    client: &reqwest::Client,
    endpoints: &WaterfallEndpoints,
    query: &LyricsQuery,
) -> Option<(LyricsDocument, Option<u64>)> {
    let title = clean_title(&query.title);
    let artist = primary_artist(&query.artist);
    let search_q = format!("{title} {artist}");
    if search_q.trim().is_empty() {
        return None;
    }

    let base = endpoints.netease_base_url.trim_end_matches('/');
    let search_url = format!(
        "{base}/api/cloudsearch/pc?type=1&limit=5&s={}",
        urlencoding::encode(&search_q)
    );
    let ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36";

    let search_resp = client
        .get(&search_url)
        .timeout(FAST_TIMEOUT)
        .header(reqwest::header::USER_AGENT, ua)
        .send()
        .await
        .ok()?;
    if !search_resp.status().is_success() {
        return None;
    }

    let search_json: Value = search_resp.json().await.ok()?;
    let songs = search_json.pointer("/result/songs")?.as_array()?;
    if songs.is_empty() {
        return None;
    }

    let candidate = if let Some(dur_ms) = query.duration_ms.filter(|&d| d > 0) {
        songs
            .iter()
            .find(|s| {
                s.get("dt")
                    .and_then(Value::as_u64)
                    .is_some_and(|dt| dt.abs_diff(dur_ms) <= 4500)
            })
            .unwrap_or(&songs[0])
    } else {
        &songs[0]
    };

    let dt_ms = candidate
        .get("dt")
        .and_then(Value::as_u64)
        .filter(|&d| d > 0);
    let song_id = candidate.get("id")?.as_u64()?;
    let lyric_url = format!("{base}/api/song/lyric?id={song_id}&lv=-1&tv=-1&rv=-1&yv=-1");
    let lyric_resp = client
        .get(&lyric_url)
        .timeout(FAST_TIMEOUT)
        .header(reqwest::header::USER_AGENT, ua)
        .send()
        .await
        .ok()?;
    if !lyric_resp.status().is_success() {
        return None;
    }

    let lyric_json: Value = lyric_resp.json().await.ok()?;
    if let Some(yrc) = lyric_json.pointer("/yrc/lyric").and_then(Value::as_str) {
        if let Some(doc) = parse_yrc(yrc) {
            return Some((doc, dt_ms));
        }
    }
    if let Some(lrc) = lyric_json.pointer("/lrc/lyric").and_then(Value::as_str) {
        if let Some(doc) = parse_lrc(lrc, query.duration_ms.or(dt_ms)) {
            return Some((doc, dt_ms));
        }
    }

    None
}

async fn fetch_from_lrclib(
    client: &reqwest::Client,
    endpoints: &WaterfallEndpoints,
    query: &LyricsQuery,
) -> Option<(LyricsDocument, Option<u64>)> {
    let title = clean_title(&query.title);
    let artist = primary_artist(&query.artist);
    let use_title = if title.is_empty() {
        query.title.as_str()
    } else {
        title.as_str()
    };
    let use_artist = if artist.is_empty() {
        query.artist.as_str()
    } else {
        artist.as_str()
    };

    let base = endpoints.lrclib_base_url.trim_end_matches('/');
    let mut url = format!(
        "{base}/api/get?track_name={}&artist_name={}",
        urlencoding::encode(use_title),
        urlencoding::encode(use_artist)
    );
    if let Some(dur_ms) = query.duration_ms.filter(|&d| d > 0) {
        let secs = (dur_ms as f64 / 1000.0).round() as u64;
        url.push_str(&format!("&duration={secs}"));
    }

    let resp = client
        .get(&url)
        .timeout(FAST_TIMEOUT)
        .header(reqwest::header::USER_AGENT, "LuckyMatch/0.1")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }

    let json: Value = resp.json().await.ok()?;
    let dur_ms = json
        .get("duration")
        .and_then(Value::as_f64)
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|s| (s * 1000.0).round() as u64);
    let synced = json.get("syncedLyrics").and_then(Value::as_str)?;
    let doc = parse_lrc(synced, query.duration_ms.or(dur_ms))?;
    Some((doc, dur_ms))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "luckymatch_waterfall_{}_{}_{}",
            tag,
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn spicy_syllable_response(text: &str) -> String {
        json!({
            "Body": {
                "Type": "Syllable",
                "EndTime": 10.0,
                "Content": [
                    {
                        "Type": "Vocal",
                        "OppositeAligned": false,
                        "Lead": {
                            "StartTime": 1.0,
                            "EndTime": 3.0,
                            "Syllables": [
                                { "Text": text, "IsPartOfWord": false, "StartTime": 1.0, "EndTime": 3.0 }
                            ]
                        }
                    }
                ]
            }
        })
        .to_string()
    }

    fn spicy_line_response(text: &str) -> String {
        json!({
            "Body": {
                "Type": "Line",
                "EndTime": 10.0,
                "Content": [
                    { "StartTime": 1.0, "EndTime": 3.0, "Text": text }
                ]
            }
        })
        .to_string()
    }

    fn amll_syllable_ttml(word: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" itunes:timing="Word">
  <body>
    <div dur="00:10.000">
      <p begin="00:01.000" end="00:03.000"><span begin="00:01.000" end="00:03.000">{word}</span></p>
    </div>
  </body>
</tt>"#
        )
    }

    fn amll_line_ttml(line: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" itunes:timing="Line">
  <body>
    <div dur="00:10.000">
      <p begin="00:01.000" end="00:03.000">{line}</p>
    </div>
  </body>
</tt>"#
        )
    }

    async fn spawn_mock_server(
        handler: impl Fn(&str) -> (u16, &'static str, String, Duration) + Send + Sync + 'static,
    ) -> WaterfallEndpoints {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = Arc::new(handler);

        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let handler = handler.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or_default();
                    let target = first_line.split_whitespace().nth(1).unwrap_or("/");
                    let (status, content_type, body, delay) = handler(target);
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    let reason = if status == 200 { "OK" } else { "Not Found" };
                    let resp = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                });
            }
        });

        let base = format!("http://{addr}");
        WaterfallEndpoints {
            spicy_base_url: format!("{base}/spicy"),
            amll_base_url: format!("{base}/amll"),
            netease_base_url: format!("{base}/netease"),
            lrclib_base_url: format!("{base}/lrclib"),
            spicy_head_start: Duration::from_millis(80),
        }
    }

    #[tokio::test]
    async fn spicy_falls_back_to_alternate_spotify_id_for_syllable_and_caches_under_primary_key() {
        let cache_dir = temp_test_dir("spicy_alt");
        let endpoints = spawn_mock_server(|path| match path {
            "/spicy/v1/lyrics/primary_reissue" => {
                (200, "application/json", spicy_line_response("Primary Line"), Duration::ZERO)
            }
            "/spicy/v1/lyrics/alt_404" => (404, "application/json", "{}".into(), Duration::ZERO),
            "/spicy/v1/lyrics/alt_syllable" => (
                200,
                "application/json",
                spicy_syllable_response("Upgraded"),
                Duration::ZERO,
            ),
            _ => (404, "text/plain", String::new(), Duration::ZERO),
        })
        .await;

        let config = LuckyMatchConfig {
            spicy_lyrics_api_key: Some("test-key".into()),
            cache_dir: Some(cache_dir.clone()),
            ..Default::default()
        };
        let query = LyricsQuery {
            title: "Good Times".into(),
            artist: "CHIC".into(),
            spotify_track_id: Some("primary_reissue".into()),
            alternate_spotify_ids: vec!["alt_404".into(), "alt_syllable".into()],
            isrc: None,
            duration_ms: Some(10_000),
        };

        let (tx, mut rx) = mpsc::unbounded_channel();
        run_waterfall_with_endpoints(
            reqwest::Client::new(),
            config,
            query.clone(),
            tx,
            false,
            false,
            endpoints,
        )
        .await;

        let res = rx.recv().await.expect("should receive spicy syllable");
        assert_eq!(res.source, LyricsSource::SpicyLyrics);
        assert!(!res.from_cache);
        assert_eq!(res.document.kind, LyricsKind::Syllable);
        assert_eq!(res.document.lines[0].text, "Upgraded");

        let (cached, cached_source) = load_cache(&cache_dir, &cache_key_for_query(&query))
            .expect("upgraded syllable should be cached under primary key");
        assert_eq!(cached_source, LyricsSource::SpicyLyrics);
        assert_eq!(cached.kind, LyricsKind::Syllable);
        assert_eq!(cached.lines[0].text, "Upgraded");

        let _ = std::fs::remove_dir_all(&cache_dir);
    }

    #[tokio::test]
    async fn spicy_keeps_primary_line_fallback_when_no_alternate_has_syllable() {
        let endpoints = spawn_mock_server(|path| match path {
            "/spicy/v1/lyrics/primary_line" => (
                200,
                "application/json",
                spicy_line_response("Primary Line"),
                Duration::ZERO,
            ),
            "/spicy/v1/lyrics/alt_line" => (
                200,
                "application/json",
                spicy_line_response("Alternate Line"),
                Duration::ZERO,
            ),
            _ => (404, "text/plain", String::new(), Duration::ZERO),
        })
        .await;

        let config = LuckyMatchConfig {
            spicy_lyrics_api_key: Some("test-key".into()),
            ..Default::default()
        };
        let query = LyricsQuery {
            title: "Song".into(),
            artist: "Artist".into(),
            spotify_track_id: Some("primary_line".into()),
            alternate_spotify_ids: vec!["alt_line".into(), "alt_missing".into()],
            isrc: None,
            duration_ms: None,
        };

        let res = fetch_lyrics_for_provider_with_endpoints(
            &reqwest::Client::new(),
            &config,
            &query,
            LyricsSource::SpicyLyrics,
            false,
            &endpoints,
        )
        .await
        .expect("should keep primary line fallback");
        assert_eq!(res.document.kind, LyricsKind::Line);
        assert_eq!(res.document.lines[0].text, "Primary Line");
    }

    #[tokio::test]
    async fn amll_falls_back_to_alternate_spotify_id_for_syllable_and_caches_under_primary_key() {
        let cache_dir = temp_test_dir("amll_alt");
        let endpoints = spawn_mock_server(|path| match path {
            "/amll/primary_id.ttml" => (
                200,
                "application/xml",
                amll_line_ttml("Primary AMLL Line"),
                Duration::ZERO,
            ),
            "/amll/alt_syllable.ttml" => (
                200,
                "application/xml",
                amll_syllable_ttml("AMLLSyllable"),
                Duration::ZERO,
            ),
            _ => (404, "text/plain", String::new(), Duration::ZERO),
        })
        .await;

        let config = LuckyMatchConfig {
            cache_dir: Some(cache_dir.clone()),
            ..Default::default()
        };
        let query = LyricsQuery {
            title: "Song".into(),
            artist: "Artist".into(),
            spotify_track_id: Some("primary_id".into()),
            alternate_spotify_ids: vec!["alt_syllable".into()],
            isrc: None,
            duration_ms: None,
        };

        let (tx, mut rx) = mpsc::unbounded_channel();
        run_waterfall_with_endpoints(
            reqwest::Client::new(),
            config,
            query.clone(),
            tx,
            false,
            false,
            endpoints,
        )
        .await;

        let res = rx.recv().await.expect("should receive amll syllable");
        assert_eq!(res.source, LyricsSource::Amll);
        assert!(!res.from_cache);
        assert_eq!(res.document.kind, LyricsKind::Syllable);
        assert_eq!(res.document.lines[0].text, "AMLLSyllable");

        let (cached, cached_source) = load_cache(&cache_dir, &cache_key_for_query(&query))
            .expect("amll syllable should be cached under primary key");
        assert_eq!(cached_source, LyricsSource::Amll);
        assert_eq!(cached.kind, LyricsKind::Syllable);
        assert_eq!(cached.lines[0].text, "AMLLSyllable");

        let _ = std::fs::remove_dir_all(&cache_dir);
    }

    #[tokio::test]
    async fn fetch_lyrics_for_provider_bypasses_cache_and_queries_each_source_directly() {
        let cache_dir = temp_test_dir("provider_cache");
        let custom_dir = temp_test_dir("provider_custom");
        std::fs::write(custom_dir.join("primary_id.lrc"), "[00:01.00]Custom Line\n").unwrap();

        let query = LyricsQuery {
            title: "Hello".into(),
            artist: "World".into(),
            spotify_track_id: Some("primary_id".into()),
            alternate_spotify_ids: vec!["alt_id".into()],
            isrc: None,
            duration_ms: Some(10_000),
        };

        // Pre-populate high-score Syllable cache to prove provider fetches bypass cache override.
        let cached_doc = LyricsDocument::from_spicy_or_cache_json(
            &serde_json::from_str::<Value>(&spicy_syllable_response("CachedSyl")).unwrap()["Body"],
        )
        .unwrap();
        save_cache(
            &cache_dir,
            &cache_key_for_query(&query),
            &cached_doc,
            LyricsSource::SpicyLyrics,
        );

        let endpoints = spawn_mock_server(|path| {
            if path == "/spicy/v1/lyrics/alt_id" {
                return (
                    200,
                    "application/json",
                    spicy_syllable_response("SpicyAlt"),
                    Duration::ZERO,
                );
            }
            if path == "/amll/alt_id.ttml" {
                return (
                    200,
                    "application/xml",
                    amll_syllable_ttml("AmllAlt"),
                    Duration::ZERO,
                );
            }
            if path.starts_with("/netease/api/cloudsearch/pc") {
                return (
                    200,
                    "application/json",
                    r#"{"result":{"songs":[{"id":42,"dt":10000}]}}"#.into(),
                    Duration::ZERO,
                );
            }
            if path.starts_with("/netease/api/song/lyric") {
                return (
                    200,
                    "application/json",
                    r#"{"yrc":{"lyric":"[1000,2000](1000,2000,0)NetEaseSyl"}}"#.into(),
                    Duration::ZERO,
                );
            }
            if path.starts_with("/lrclib/api/get") {
                return (
                    200,
                    "application/json",
                    r#"{"duration":10.0,"syncedLyrics":"[00:01.00]LrcLib Line"}"#.into(),
                    Duration::ZERO,
                );
            }
            (404, "text/plain", String::new(), Duration::ZERO)
        })
        .await;

        let config = LuckyMatchConfig {
            spicy_lyrics_api_key: Some("k".into()),
            cache_dir: Some(cache_dir.clone()),
            custom_lyrics_dir: Some(custom_dir.clone()),
            ..Default::default()
        };
        let client = reqwest::Client::new();

        let custom = fetch_lyrics_for_provider_with_endpoints(
            &client,
            &config,
            &query,
            LyricsSource::Custom,
            false,
            &endpoints,
        )
        .await
        .expect("custom");
        assert_eq!(custom.source, LyricsSource::Custom);
        assert!(!custom.from_cache);
        assert_eq!(custom.document.lines[0].text, "Custom Line");

        let cache = fetch_lyrics_for_provider_with_endpoints(
            &client,
            &config,
            &query,
            LyricsSource::Cache,
            false,
            &endpoints,
        )
        .await
        .expect("cache");
        assert_eq!(cache.source, LyricsSource::SpicyLyrics);
        assert!(cache.from_cache);
        assert_eq!(cache.document.lines[0].text, "CachedSyl");

        let spicy = fetch_lyrics_for_provider_with_endpoints(
            &client,
            &config,
            &query,
            LyricsSource::SpicyLyrics,
            false,
            &endpoints,
        )
        .await
        .expect("spicy");
        assert_eq!(spicy.source, LyricsSource::SpicyLyrics);
        assert!(!spicy.from_cache);
        assert_eq!(spicy.document.lines[0].text, "SpicyAlt");

        let amll = fetch_lyrics_for_provider_with_endpoints(
            &client,
            &config,
            &query,
            LyricsSource::Amll,
            false,
            &endpoints,
        )
        .await
        .expect("amll");
        assert_eq!(amll.source, LyricsSource::Amll);
        assert_eq!(amll.document.lines[0].text, "AmllAlt");

        let netease = fetch_lyrics_for_provider_with_endpoints(
            &client,
            &config,
            &query,
            LyricsSource::NetEase,
            false,
            &endpoints,
        )
        .await
        .expect("netease");
        assert_eq!(netease.source, LyricsSource::NetEase);
        assert_eq!(netease.document.kind, LyricsKind::Syllable);
        assert_eq!(netease.document.lines[0].text, "NetEaseSyl");

        let lrclib = fetch_lyrics_for_provider_with_endpoints(
            &client,
            &config,
            &query,
            LyricsSource::LrcLib,
            false,
            &endpoints,
        )
        .await
        .expect("lrclib");
        assert_eq!(lrclib.source, LyricsSource::LrcLib);
        assert_eq!(lrclib.document.kind, LyricsKind::Line);
        assert_eq!(lrclib.document.lines[0].text, "LrcLib Line");

        let _ = std::fs::remove_dir_all(&cache_dir);
        let _ = std::fs::remove_dir_all(&custom_dir);
    }

    #[tokio::test]
    async fn streaming_all_emits_lower_scoring_discovered_candidates_while_default_filters_them() {
        let endpoints = spawn_mock_server(|path| {
            if path == "/spicy/v1/lyrics/track1" {
                // Finishes slightly after spicy_head_start with Line (score 60)
                return (
                    200,
                    "application/json",
                    spicy_line_response("Slow Spicy Line"),
                    Duration::from_millis(160),
                );
            }
            if path.starts_with("/netease/api/cloudsearch/pc") {
                return (
                    200,
                    "application/json",
                    r#"{"result":{"songs":[{"id":99,"dt":10000}]}}"#.into(),
                    Duration::ZERO,
                );
            }
            if path.starts_with("/netease/api/song/lyric") {
                return (
                    200,
                    "application/json",
                    r#"{"yrc":{"lyric":"[1000,2000](1000,2000,0)NetEaseSyl"}}"#.into(),
                    Duration::ZERO,
                );
            }
            (404, "text/plain", String::new(), Duration::ZERO)
        })
        .await;

        let config = LuckyMatchConfig {
            spicy_lyrics_api_key: Some("k".into()),
            ..Default::default()
        };
        let query = LyricsQuery {
            title: "Track".into(),
            artist: "Singer".into(),
            spotify_track_id: Some("track1".into()),
            alternate_spotify_ids: Vec::new(),
            isrc: None,
            duration_ms: Some(10_000),
        };

        // Strict streaming: NetEase Syllable (75) arrives first; slow Spicy Line (60) is suppressed.
        let (tx_strict, mut rx_strict) = mpsc::unbounded_channel();
        run_waterfall_with_endpoints(
            reqwest::Client::new(),
            config.clone(),
            query.clone(),
            tx_strict,
            false,
            false,
            endpoints.clone(),
        )
        .await;
        let mut strict_sources = Vec::new();
        while let Some(res) = rx_strict.recv().await {
            strict_sources.push(res.source);
        }
        assert_eq!(strict_sources, vec![LyricsSource::NetEase]);

        // Emit-all streaming: both NetEase Syllable (75) and slow Spicy Line (60) are emitted.
        let (tx_all, mut rx_all) = mpsc::unbounded_channel();
        run_waterfall_with_endpoints(
            reqwest::Client::new(),
            config,
            query,
            tx_all,
            true,
            false,
            endpoints,
        )
        .await;
        let mut all_sources = Vec::new();
        while let Some(res) = rx_all.recv().await {
            all_sources.push(res.source);
        }
        assert_eq!(
            all_sources,
            vec![LyricsSource::NetEase, LyricsSource::SpicyLyrics]
        );
    }

    #[tokio::test]
    async fn cache_preserves_source_and_bypass_cache_overwrites_with_live_lyrics() {
        let cache_dir = temp_test_dir("cache_source_refresh");
        let query = LyricsQuery {
            title: "Track".into(),
            artist: "Artist".into(),
            spotify_track_id: Some("track_refresh".into()),
            alternate_spotify_ids: Vec::new(),
            isrc: None,
            duration_ms: Some(10_000),
        };
        let key = cache_key_for_query(&query);

        // Pre-populate legacy cache JSON without a "Source" field.
        let legacy_doc = LyricsDocument::from_spicy_or_cache_json(
            &serde_json::from_str::<Value>(&spicy_syllable_response("LegacyCached")).unwrap()
                ["Body"],
        )
        .unwrap();
        std::fs::write(
            cache_dir.join(format!("{key}.json")),
            serde_json::to_string_pretty(&legacy_doc.to_cache_json()).unwrap(),
        )
        .unwrap();

        let endpoints = spawn_mock_server(|path| {
            if path == "/spicy/v1/lyrics/track_refresh" {
                return (
                    200,
                    "application/json",
                    spicy_syllable_response("FreshSpicy"),
                    Duration::ZERO,
                );
            }
            if path == "/amll/track_refresh.ttml" {
                return (
                    200,
                    "application/xml",
                    amll_syllable_ttml("FreshAmll"),
                    Duration::ZERO,
                );
            }
            (404, "text/plain", String::new(), Duration::ZERO)
        })
        .await;

        let config = LuckyMatchConfig {
            spicy_lyrics_api_key: Some("k".into()),
            cache_dir: Some(cache_dir.clone()),
            ..Default::default()
        };
        let client = reqwest::Client::new();

        // Normal waterfall loads legacy cache with LyricsSource::Cache and from_cache = true.
        let (tx1, mut rx1) = mpsc::unbounded_channel();
        run_waterfall_with_endpoints(
            client.clone(),
            config.clone(),
            query.clone(),
            tx1,
            false,
            false,
            endpoints.clone(),
        )
        .await;
        let first = rx1.recv().await.expect("legacy cache hit");
        assert_eq!(first.source, LyricsSource::Cache);
        assert!(first.from_cache);
        assert_eq!(first.document.lines[0].text, "LegacyCached");

        // Bypass-cache waterfall fetches live SpicyLyrics and overwrites cache with "Source": "SpicyLyrics".
        let (tx2, mut rx2) = mpsc::unbounded_channel();
        run_waterfall_with_endpoints(
            client.clone(),
            config.clone(),
            query.clone(),
            tx2,
            false,
            true,
            endpoints.clone(),
        )
        .await;
        let fresh = rx2.recv().await.expect("fresh spicy");
        assert_eq!(fresh.source, LyricsSource::SpicyLyrics);
        assert!(!fresh.from_cache);
        assert_eq!(fresh.document.lines[0].text, "FreshSpicy");

        // Subsequent normal waterfall loads from cache with real source = SpicyLyrics and from_cache = true.
        let (tx3, mut rx3) = mpsc::unbounded_channel();
        run_waterfall_with_endpoints(
            client.clone(),
            config.clone(),
            query.clone(),
            tx3,
            false,
            false,
            endpoints.clone(),
        )
        .await;
        let cached_spicy = rx3.recv().await.expect("cached spicy");
        assert_eq!(cached_spicy.source, LyricsSource::SpicyLyrics);
        assert!(cached_spicy.from_cache);
        assert_eq!(cached_spicy.document.lines[0].text, "FreshSpicy");

        // Refreshing a specific provider updates the disk cache with that provider's Source.
        let refreshed_amll = fetch_lyrics_for_provider_with_endpoints(
            &client,
            &config,
            &query,
            LyricsSource::Amll,
            true,
            &endpoints,
        )
        .await
        .expect("refreshed amll");
        assert_eq!(refreshed_amll.source, LyricsSource::Amll);
        assert!(!refreshed_amll.from_cache);
        let (reloaded_doc, reloaded_source) =
            load_cache(&cache_dir, &key).expect("updated cache");
        assert_eq!(reloaded_source, LyricsSource::Amll);
        assert_eq!(reloaded_doc.lines[0].text, "FreshAmll");

        let _ = std::fs::remove_dir_all(&cache_dir);
    }
}
