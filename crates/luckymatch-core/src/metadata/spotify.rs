use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::RwLock;

use crate::error::CoreError;
use crate::lyrics::normalize::{clean_title, primary_artist};

const DEFAULT_SPOTIFY_TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
const DEFAULT_SPOTIFY_API_BASE_URL: &str = "https://api.spotify.com";
const MAX_ALTERNATE_TRACK_IDS: usize = 4;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpotifyTrackInfo {
    pub track_id: String,
    #[serde(default)]
    pub alternate_track_ids: Vec<String>,
    pub name: String,
    pub artist: String,
    pub duration_ms: u64,
    pub album_art: Option<String>,
}

#[derive(Debug, Clone)]
struct CachedToken {
    access_token: String,
    expires_at: Instant,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
}

/// Resolves Spotify Track IDs and track durations using Spotify Client Credentials.
#[derive(Clone)]
pub struct SpotifyResolver {
    client: reqwest::Client,
    client_id: Option<String>,
    client_secret: Option<String>,
    token: Arc<RwLock<Option<CachedToken>>>,
    token_url: String,
    api_base_url: String,
}

impl SpotifyResolver {
    pub fn new(
        client: reqwest::Client,
        client_id: Option<String>,
        client_secret: Option<String>,
    ) -> Self {
        Self {
            client,
            client_id,
            client_secret,
            token: Arc::new(RwLock::new(None)),
            token_url: DEFAULT_SPOTIFY_TOKEN_URL.to_string(),
            api_base_url: DEFAULT_SPOTIFY_API_BASE_URL.to_string(),
        }
    }

    #[cfg(test)]
    fn with_endpoints(
        client: reqwest::Client,
        client_id: Option<String>,
        client_secret: Option<String>,
        token_url: String,
        api_base_url: String,
    ) -> Self {
        Self {
            client,
            client_id,
            client_secret,
            token: Arc::new(RwLock::new(None)),
            token_url,
            api_base_url,
        }
    }

    pub fn is_configured(&self) -> bool {
        self.client_id.is_some() && self.client_secret.is_some()
    }

    /// Resolve a Spotify track by ISRC first, falling back to cleaned title + primary artist.
    /// Even when ISRC succeeds, also runs a cleaned title + primary artist search (limit 5)
    /// to collect up to 4 deduplicated alternate Spotify Track IDs for lyrics fallback.
    /// Returns `Ok(None)` cleanly when Spotify credentials are not configured.
    pub async fn resolve(
        &self,
        isrc: Option<&str>,
        title: &str,
        artist: &str,
    ) -> Result<Option<SpotifyTrackInfo>, CoreError> {
        if !self.is_configured() {
            return Ok(None);
        }

        let token = self.get_token().await?;

        let cleaned = clean_title(title);
        let primary = primary_artist(artist);
        let search_title = if cleaned.is_empty() { title } else { &cleaned };
        let search_artist = if primary.is_empty() { artist } else { &primary };
        let text_query = format!("{search_title} {search_artist}");

        let mut isrc_hit = None;
        if let Some(code) = isrc.map(str::trim).filter(|s| !s.is_empty()) {
            let query = format!("isrc:{code}");
            if let Some(hit) = self.search_tracks(&token, &query, 1).await? {
                isrc_hit = hit.into_iter().next();
            }
        }

        if let Some(mut primary_track) = isrc_hit {
            if !text_query.trim().is_empty() {
                match self.search_tracks(&token, &text_query, 5).await {
                    Ok(Some(items)) => {
                        primary_track.alternate_track_ids = collect_alternate_track_ids(
                            &items,
                            &primary_track.track_id,
                            search_title,
                            search_artist,
                        );
                    }
                    Ok(None) => {}
                    Err(err) => {
                        tracing::debug!(
                            "Spotify alternate track search failed after ISRC hit: {err}"
                        );
                    }
                }
            }
            return Ok(Some(primary_track));
        }

        if text_query.trim().is_empty() {
            return Ok(None);
        }

        let candidates = self.search_tracks(&token, &text_query, 5).await?;
        let Some(items) = candidates else {
            return Ok(None);
        };

        let Some(mut best) = pick_best_candidate(&items, search_title, search_artist) else {
            return Ok(None);
        };
        best.alternate_track_ids =
            collect_alternate_track_ids(&items, &best.track_id, search_title, search_artist);
        Ok(Some(best))
    }

    async fn get_token(&self) -> Result<String, CoreError> {
        {
            let guard = self.token.read().await;
            if let Some(tok) = guard.as_ref() {
                if Instant::now() < tok.expires_at {
                    return Ok(tok.access_token.clone());
                }
            }
        }

        let (Some(id), Some(secret)) = (&self.client_id, &self.client_secret) else {
            return Err(CoreError::SpotifyAuth(
                "missing Spotify client_id or client_secret".to_string(),
            ));
        };

        let basic = STANDARD.encode(format!("{id}:{secret}"));
        let resp = self
            .client
            .post(&self.token_url)
            .header(reqwest::header::AUTHORIZATION, format!("Basic {basic}"))
            .form(&[("grant_type", "client_credentials")])
            .send()
            .await
            .map_err(|e| CoreError::SpotifyAuth(format!("token request failed: {e}")))?;

        if !resp.status().is_success() {
            return Err(CoreError::SpotifyAuth(format!(
                "token endpoint returned HTTP {}",
                resp.status()
            )));
        }

        let parsed: TokenResponse = resp
            .json()
            .await
            .map_err(|e| CoreError::SpotifyAuth(format!("token JSON parse failed: {e}")))?;

        let ttl = Duration::from_secs(parsed.expires_in.saturating_sub(60).max(30));
        let token = parsed.access_token.clone();
        let mut guard = self.token.write().await;
        *guard = Some(CachedToken {
            access_token: parsed.access_token,
            expires_at: Instant::now() + ttl,
        });

        Ok(token)
    }

    async fn search_tracks(
        &self,
        token: &str,
        query: &str,
        limit: u8,
    ) -> Result<Option<Vec<SpotifyTrackInfo>>, CoreError> {
        let encoded = urlencoding::encode(query);
        let base = self.api_base_url.trim_end_matches('/');
        let url = format!("{base}/v1/search?q={encoded}&type=track&limit={limit}");

        let resp = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| CoreError::Http(format!("Spotify search failed: {e}")))?;

        if resp.status().as_u16() == 401 {
            // Token expired early; clear cache once.
            *self.token.write().await = None;
            return Err(CoreError::SpotifyAuth("Spotify token rejected (401)".into()));
        }
        if !resp.status().is_success() {
            return Err(CoreError::Http(format!(
                "Spotify search returned HTTP {}",
                resp.status()
            )));
        }

        let json: Value = resp
            .json()
            .await
            .map_err(|e| CoreError::Json(format!("Spotify search parse failed: {e}")))?;

        let Some(items) = json.pointer("/tracks/items").and_then(Value::as_array) else {
            return Ok(None);
        };

        let tracks = items.iter().filter_map(parse_spotify_track).collect();
        Ok(Some(tracks))
    }
}

fn parse_spotify_track(item: &Value) -> Option<SpotifyTrackInfo> {
    let track_id = item.get("id")?.as_str()?.to_string();
    let name = item.get("name")?.as_str()?.to_string();
    let duration_ms = item.get("duration_ms").and_then(Value::as_u64).unwrap_or(0);
    let artist = item
        .get("artists")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|a| a.get("name"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let album_art = item
        .pointer("/album/images/0/url")
        .and_then(Value::as_str)
        .map(str::to_string);

    Some(SpotifyTrackInfo {
        track_id,
        alternate_track_ids: Vec::new(),
        name,
        artist,
        duration_ms,
        album_art,
    })
}

fn normalize_cmp(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalized_cleaned_title(title: &str) -> String {
    let cleaned = clean_title(title);
    if cleaned.is_empty() {
        normalize_cmp(title)
    } else {
        normalize_cmp(&cleaned)
    }
}

fn normalized_primary_artist(artist: &str) -> String {
    let primary = primary_artist(artist);
    if primary.is_empty() {
        normalize_cmp(artist)
    } else {
        normalize_cmp(&primary)
    }
}

fn pick_best_candidate(
    items: &[SpotifyTrackInfo],
    want_title: &str,
    want_artist: &str,
) -> Option<SpotifyTrackInfo> {
    let wt = normalized_cleaned_title(want_title);
    let wa = normalized_primary_artist(want_artist);

    if let Some(exact) = items.iter().find(|it| {
        normalized_cleaned_title(&it.name) == wt && normalized_primary_artist(&it.artist) == wa
    }) {
        return Some(exact.clone());
    }

    items
        .iter()
        .find(|it| normalized_primary_artist(&it.artist) == wa)
        .cloned()
}

fn collect_alternate_track_ids(
    items: &[SpotifyTrackInfo],
    primary_track_id: &str,
    want_title: &str,
    want_artist: &str,
) -> Vec<String> {
    let wt = normalized_cleaned_title(want_title);
    let wa = normalized_primary_artist(want_artist);
    let mut alternates = Vec::new();

    for item in items {
        let id = item.track_id.trim();
        if id.is_empty() || id == primary_track_id {
            continue;
        }
        if normalized_cleaned_title(&item.name) != wt
            || normalized_primary_artist(&item.artist) != wa
        {
            continue;
        }
        if !alternates.iter().any(|existing| existing == id) {
            alternates.push(id.to_string());
            if alternates.len() >= MAX_ALTERNATE_TRACK_IDS {
                break;
            }
        }
    }

    alternates
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn make_track(id: &str, name: &str, artist: &str) -> SpotifyTrackInfo {
        SpotifyTrackInfo {
            track_id: id.to_string(),
            alternate_track_ids: Vec::new(),
            name: name.to_string(),
            artist: artist.to_string(),
            duration_ms: 210_000,
            album_art: None,
        }
    }

    #[test]
    fn collects_deduplicated_matching_alternate_ids_up_to_four() {
        let items = vec![
            make_track("primary_id", "Good Times", "CHIC"),
            make_track("alt_1", "Good Times - 2018 Remaster", "CHIC"),
            make_track("alt_1", "Good Times", "CHIC"), // duplicate
            make_track("wrong_artist", "Good Times", "Other Band"),
            make_track("wrong_title", "Le Freak", "CHIC"),
            make_track("alt_2", "Good Times (Official Audio)", "CHIC & Friends"),
            make_track("alt_3", "Good Times", "CHIC"),
            make_track("alt_4", "Good Times - Remastered 2011", "CHIC"),
            make_track("alt_5_ignored", "Good Times", "CHIC"),
        ];

        let alts = collect_alternate_track_ids(&items, "primary_id", "Good Times", "CHIC");
        assert_eq!(alts, vec!["alt_1", "alt_2", "alt_3", "alt_4"]);
    }

    async fn spawn_mock_spotify_server(
        handler: impl Fn(&str) -> (u16, String) + Send + Sync + 'static,
    ) -> String {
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
                    let (status, body) = handler(target);
                    let reason = if status == 200 { "OK" } else { "Not Found" };
                    let resp = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                });
            }
        });

        format!("http://{addr}")
    }

    #[tokio::test]
    async fn resolve_collects_alternates_even_when_isrc_matches() {
        let base = spawn_mock_spotify_server(|path| {
            if path.starts_with("/api/token") {
                return (
                    200,
                    r#"{"access_token":"tok123","expires_in":3600}"#.to_string(),
                );
            }
            if path.contains("isrc%3AUSAT20000001") {
                return (
                    200,
                    r#"{"tracks":{"items":[{"id":"isrc_reissue","name":"Good Times - 12\" Single","duration_ms":222000,"artists":[{"name":"CHIC"}]}]}}"#
                        .to_string(),
                );
            }
            if path.contains("limit=5") {
                return (
                    200,
                    r#"{"tracks":{"items":[
                        {"id":"isrc_reissue","name":"Good Times","duration_ms":222000,"artists":[{"name":"CHIC"}]},
                        {"id":"album_orig","name":"Good Times","duration_ms":222000,"artists":[{"name":"CHIC"}]},
                        {"id":"remaster_2018","name":"Good Times - 2018 Remaster","duration_ms":222000,"artists":[{"name":"CHIC"}]},
                        {"id":"different_song","name":"Le Freak","duration_ms":200000,"artists":[{"name":"CHIC"}]}
                    ]}}"#
                        .to_string(),
                );
            }
            (404, "{}".to_string())
        })
        .await;

        let resolver = SpotifyResolver::with_endpoints(
            reqwest::Client::new(),
            Some("id".into()),
            Some("secret".into()),
            format!("{base}/api/token"),
            base,
        );

        let info = resolver
            .resolve(Some("USAT20000001"), "Good Times - 2018 Remaster", "CHIC")
            .await
            .expect("resolve ok")
            .expect("track info");

        assert_eq!(info.track_id, "isrc_reissue");
        assert_eq!(info.alternate_track_ids, vec!["album_orig", "remaster_2018"]);
    }

    #[tokio::test]
    async fn resolve_populates_alternates_when_falling_back_to_text_search() {
        let base = spawn_mock_spotify_server(|path| {
            if path.starts_with("/api/token") {
                return (
                    200,
                    r#"{"access_token":"tok123","expires_in":3600}"#.to_string(),
                );
            }
            if path.contains("isrc%3AMISSING") {
                return (200, r#"{"tracks":{"items":[]}}"#.to_string());
            }
            if path.contains("limit=5") {
                return (
                    200,
                    r#"{"tracks":{"items":[
                        {"id":"main_id","name":"Blinding Lights","duration_ms":200040,"artists":[{"name":"The Weeknd"}]},
                        {"id":"deluxe_id","name":"Blinding Lights","duration_ms":200040,"artists":[{"name":"The Weeknd"}]},
                        {"id":"radio_id","name":"Blinding Lights (Official Audio)","duration_ms":200040,"artists":[{"name":"The Weeknd"}]},
                        {"id":"cover_id","name":"Blinding Lights","duration_ms":200040,"artists":[{"name":"Cover Artist"}]}
                    ]}}"#
                        .to_string(),
                );
            }
            (404, "{}".to_string())
        })
        .await;

        let resolver = SpotifyResolver::with_endpoints(
            reqwest::Client::new(),
            Some("id".into()),
            Some("secret".into()),
            format!("{base}/api/token"),
            base,
        );

        let info = resolver
            .resolve(Some("MISSING"), "Blinding Lights", "The Weeknd")
            .await
            .expect("resolve ok")
            .expect("track info");

        assert_eq!(info.track_id, "main_id");
        assert_eq!(info.alternate_track_ids, vec!["deluxe_id", "radio_id"]);
    }
}
