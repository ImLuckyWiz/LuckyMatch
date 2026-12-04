use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::RenderImage;
use image::Frame;
#[cfg(windows)]
use luckymatch_core::download_asset_to_file;
use luckymatch_core::{
    check_latest_release, LuckyMatchConfig, LuckyMatchEngine, LyricsKind,
    LyricsQuery, LyricsResult, LyricsSource, RecognizedTrack, ReleaseInfo, UpdateCheckResult,
};
use smallvec::SmallVec;
use tokio::sync::mpsc as tokio_mpsc;

use crate::audio_capture::{capture_clip, CaptureSource, StreamingCapture};
use crate::settings::save_desktop_credentials;

const AUTO_SYNC_CAPTURE_SECONDS: f32 = 10.5;
const PROGRESSIVE_WINDOW_SECONDS: f32 = 12.0;
const PROGRESSIVE_CHECKPOINTS: [f32; 3] = [3.5, 7.0, 11.5];
const PROGRESSIVE_SLIDE_STEP_SECONDS: f32 = 4.5;
const PROGRESSIVE_MAX_SECONDS: f32 = 45.0;
const AUTO_REVERIFY_SECS: u64 = 45;
const SILENCE_RMS_THRESHOLD: f32 = 0.0005;
const NEXT_SONG_INITIAL_SILENCE_TIMEOUT_SEC: f32 = 25.0;
const NEXT_SONG_RETRY_SILENCE_TIMEOUT_SEC: f32 = 4.5;
const NEXT_SONG_NO_MATCH_RETRY_SECS: u64 = 6;
const NEXT_SONG_SILENT_RETRY_SECS: u64 = 10;
const NEXT_SONG_AUDIO_LEVEL_THRESHOLD: f32 = 0.003;
const MID_SONG_REVERIFY_END_MARGIN_SEC: f64 = 18.0;

#[derive(Debug, Clone)]
pub enum BackendStatus {
    Idle,
    Capturing {
        source: CaptureSource,
        started_at: Instant,
        duration_sec: Option<f32>,
    },
    Identifying,
    SilentAudio,
    NoMatch,
    Error(String),
}

#[derive(Debug, Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    #[cfg_attr(not(windows), allow(dead_code))]
    Downloading {
        version: String,
        progress: Option<f32>,
    },
    #[cfg_attr(not(windows), allow(dead_code))]
    Launching {
        version: String,
    },
    Error(String),
}

#[derive(Debug)]
pub enum BackendCommand {
    IdentifyNow,
    IdentifyNextSong {
        prev_pos_sec: f64,
        duration_sec: Option<f64>,
    },
    CancelIdentify,
    SetSource(CaptureSource),
    SetAutoSync(bool),
    SetPlaybackPaused(bool),
    DeferMidSongReverify,
    SelectLyricsProvider(Option<LyricsSource>),
    SetPreferredProvider(Option<LyricsSource>),
    RefreshLyrics { source: Option<LyricsSource> },
    ReloadConfig(LuckyMatchConfig),
    ClearLyricsCache,
    CheckForUpdates { manual: bool },
    InstallUpdate(ReleaseInfo),
    Shutdown,
}

pub enum BackendEvent {
    StatusChanged(BackendStatus),
    TrackMatched {
        track: RecognizedTrack,
        same_song: bool,
        is_manual: bool,
        force_resync: bool,
    },
    LyricsUpdated {
        result: LyricsResult,
        force_replace: bool,
    },
    LyricsRefreshing(bool),
    LyricsProvidersUpdated(Vec<(LyricsSource, LyricsKind)>),
    LyricsProviderUnavailable(LyricsSource),
    ConfigLoaded(LuckyMatchConfig),
    ConfigSaveError(String),
    CacheStatus {
        count: usize,
        cache_dir: Option<PathBuf>,
        custom_dir: Option<PathBuf>,
    },
    CoverLoaded {
        art_url: String,
        image: Arc<RenderImage>,
        accent_rgb: (u8, u8, u8),
    },
    UpdateStateChanged(UpdateState),
    #[cfg_attr(not(windows), allow(dead_code))]
    QuitForUpdate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TrackSignature {
    isrc: Option<String>,
    spotify_id: Option<String>,
    title_artist_norm: String,
}

impl TrackSignature {
    fn from_track(track: &RecognizedTrack) -> Self {
        let norm = format!(
            "{}|{}",
            track.recognition.title.trim().to_lowercase(),
            track.recognition.artist.trim().to_lowercase()
        );
        Self {
            isrc: track.recognition.isrc.clone(),
            spotify_id: track.recognition.spotify_track_id.clone(),
            title_artist_norm: norm,
        }
    }

    fn matches(&self, other: &Self) -> bool {
        if self.spotify_id.is_some() && self.spotify_id == other.spotify_id {
            return true;
        }
        if self.isrc.is_some() && self.isrc == other.isrc {
            return true;
        }
        self.title_artist_norm == other.title_artist_norm
    }
}

#[derive(Default)]
struct LyricsStore {
    generation: u64,
    query: Option<LyricsQuery>,
    available: HashMap<LyricsSource, LyricsResult>,
    pinned_provider: Option<LyricsSource>,
    preferred_provider: Option<LyricsSource>,
    active_source: Option<LyricsSource>,
    active_score: u8,
}

fn provider_order_key(src: LyricsSource) -> u8 {
    match src {
        LyricsSource::Custom => 0,
        LyricsSource::SpicyLyrics => 1,
        LyricsSource::Amll => 2,
        LyricsSource::NetEase => 3,
        LyricsSource::LrcLib => 4,
        LyricsSource::Cache => 5,
    }
}

fn snapshot_providers(available: &HashMap<LyricsSource, LyricsResult>) -> Vec<(LyricsSource, LyricsKind)> {
    let mut list: Vec<(LyricsSource, LyricsKind)> = available
        .iter()
        .map(|(&src, res)| (src, res.document.kind))
        .collect();
    list.sort_by_key(|(src, _)| provider_order_key(*src));
    list
}

fn best_available(available: &HashMap<LyricsSource, LyricsResult>) -> Option<LyricsResult> {
    available
        .values()
        .max_by(|a, b| {
            a.quality_score()
                .cmp(&b.quality_score())
                .then_with(|| provider_order_key(b.source).cmp(&provider_order_key(a.source)))
        })
        .cloned()
}

fn insert_candidate(available: &mut HashMap<LyricsSource, LyricsResult>, res: LyricsResult) {
    let should_insert = available
        .get(&res.source)
        .is_none_or(|existing| res.quality_score() >= existing.quality_score());
    if should_insert {
        available.insert(res.source, res);
    }
}

pub(crate) fn count_cache_json_files(cache_dir: Option<&Path>) -> usize {
    let Some(dir) = cache_dir else {
        return 0;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| {
            let path = entry.path();
            path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        })
        .count()
}

pub(crate) fn clear_cache_json_files(cache_dir: Option<&Path>) -> usize {
    let Some(dir) = cache_dir else {
        return 0;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            let _ = std::fs::remove_file(&path);
        }
    }
    count_cache_json_files(Some(dir))
}

pub struct BackendHandle {
    pub cmd_tx: tokio_mpsc::UnboundedSender<BackendCommand>,
    pub event_rx: std_mpsc::Receiver<BackendEvent>,
    pub live_level: Arc<AtomicU32>,
}

pub fn spawn_backend(
    initial_source: CaptureSource,
    initial_auto_sync: bool,
    initial_preferred_provider: Option<LyricsSource>,
) -> BackendHandle {
    let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel();
    let (event_tx, event_rx) = std_mpsc::channel();
    let live_level = Arc::new(AtomicU32::new(0.0f32.to_bits()));
    let live_level_worker = live_level.clone();

    std::thread::Builder::new()
        .name("luckymatch-worker".to_string())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(err) => {
                    let _ = event_tx.send(BackendEvent::StatusChanged(BackendStatus::Error(
                        format!("Failed to start Tokio runtime: {err}"),
                    )));
                    return;
                }
            };

            rt.block_on(worker_loop(
                cmd_rx,
                event_tx,
                live_level_worker,
                initial_source,
                initial_auto_sync,
                initial_preferred_provider,
            ));
        })
        .expect("failed to spawn luckymatch-worker thread");

    BackendHandle {
        cmd_tx,
        event_rx,
        live_level,
    }
}

fn fill_default_desktop_dirs(cfg: &mut LuckyMatchConfig) {
    let local_data_dir = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("LuckyMatch"))
        .filter(|_| !PathBuf::from("Cargo.toml").exists());

    if cfg.cache_dir.is_none() {
        cfg.cache_dir = Some(match &local_data_dir {
            Some(base) => base.join("cache").join("lyrics"),
            None => PathBuf::from("cache").join("lyrics"),
        });
    }
    if cfg.custom_lyrics_dir.is_none() {
        cfg.custom_lyrics_dir = Some(match &local_data_dir {
            Some(base) => base.join("lyrics_custom"),
            None => PathBuf::from("lyrics_custom"),
        });
    }
}

struct LoadedDesktopConfig {
    resolved: LuckyMatchConfig,
    explicit_cache_dir: Option<PathBuf>,
    explicit_custom_dir: Option<PathBuf>,
}

fn load_desktop_config() -> LoadedDesktopConfig {
    let is_dev = PathBuf::from("Cargo.toml").exists();
    let cwd_cfg = PathBuf::from("config.json");
    let exe_cfg = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|dir| dir.join("config.json")))
        .filter(|p| p.exists());
    let appdata_dir = std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("LuckyMatch"));
    let appdata_cfg = appdata_dir
        .as_ref()
        .map(|d| d.join("config.json"))
        .filter(|p| p.exists());

    let config_path = if is_dev && cwd_cfg.exists() {
        Some(cwd_cfg)
    } else if appdata_cfg.is_some() {
        appdata_cfg
    } else if cwd_cfg.exists() {
        Some(cwd_cfg)
    } else {
        exe_cfg
    };

    let mut cfg = LuckyMatchConfig::load(config_path.as_deref());
    let explicit_cache_dir = cfg.cache_dir.clone();
    let explicit_custom_dir = cfg.custom_lyrics_dir.clone();
    fill_default_desktop_dirs(&mut cfg);
    LoadedDesktopConfig {
        resolved: cfg,
        explicit_cache_dir,
        explicit_custom_dir,
    }
}

struct WorkerState<'a> {
    engine: LuckyMatchEngine,
    explicit_cache_dir: Option<PathBuf>,
    explicit_custom_dir: Option<PathBuf>,
    cmd_rx: &'a mut tokio_mpsc::UnboundedReceiver<BackendCommand>,
    event_tx: &'a std_mpsc::Sender<BackendEvent>,
    live_level: &'a Arc<AtomicU32>,
    source: CaptureSource,
    auto_sync: bool,
    playback_paused: bool,
    awaiting_next_song: bool,
    next_song_prev_pos_sec: f64,
    next_song_duration_sec: Option<f64>,
    next_song_silence_retry: bool,
    current_sig: Option<TrackSignature>,
    lyrics_store: Arc<Mutex<LyricsStore>>,
    lyrics_task: Option<tokio::task::JoinHandle<()>>,
    provider_fetch_task: Option<tokio::task::JoinHandle<()>>,
    cover_task: Option<tokio::task::JoinHandle<()>>,
    update_task: Option<tokio::task::JoinHandle<()>>,
    next_auto_at: Option<Instant>,
}

impl<'a> WorkerState<'a> {
    fn emit_cache_status(&self) {
        let cfg = self.engine.config();
        let count = count_cache_json_files(cfg.cache_dir.as_deref());
        let _ = self.event_tx.send(BackendEvent::CacheStatus {
            count,
            cache_dir: cfg.cache_dir.clone(),
            custom_dir: cfg.custom_lyrics_dir.clone(),
        });
    }

    fn clear_lyrics_cache(&self) {
        let cfg = self.engine.config();
        let remaining = clear_cache_json_files(cfg.cache_dir.as_deref());
        let _ = self.event_tx.send(BackendEvent::CacheStatus {
            count: remaining,
            cache_dir: cfg.cache_dir.clone(),
            custom_dir: cfg.custom_lyrics_dir.clone(),
        });
    }

    fn reload_config(&mut self, mut incoming: LuckyMatchConfig) {
        // Persist credentials while preserving any custom cacheDir / customLyricsDir in config.json.
        if let Err(err) = save_desktop_credentials(
            &incoming,
            self.explicit_cache_dir.clone(),
            self.explicit_custom_dir.clone(),
        ) {
            let _ = self.event_tx.send(BackendEvent::ConfigSaveError(err.clone()));
            let _ = self
                .event_tx
                .send(BackendEvent::StatusChanged(BackendStatus::Error(err)));
            return;
        }

        if incoming.cache_dir.is_none() {
            incoming.cache_dir = self.engine.config().cache_dir.clone();
        }
        if incoming.custom_lyrics_dir.is_none() {
            incoming.custom_lyrics_dir = self.engine.config().custom_lyrics_dir.clone();
        }
        fill_default_desktop_dirs(&mut incoming);

        match LuckyMatchEngine::new(incoming) {
            Ok(new_engine) => {
                self.engine = new_engine;
                let _ = self
                    .event_tx
                    .send(BackendEvent::ConfigLoaded(self.engine.config().clone()));
                self.emit_cache_status();
            }
            Err(err) => {
                let msg = format!("Failed to reload engine config: {err}");
                let _ = self.event_tx.send(BackendEvent::ConfigSaveError(msg.clone()));
                let _ = self
                    .event_tx
                    .send(BackendEvent::StatusChanged(BackendStatus::Error(msg)));
            }
        }
    }

    fn set_preferred_provider(&mut self, pref: Option<LyricsSource>) {
        let normalized = pref.filter(|&s| s != LyricsSource::Cache);
        if let Ok(mut store) = self.lyrics_store.lock() {
            store.preferred_provider = normalized;
        }
    }

    fn select_lyrics_provider(&mut self, choice: Option<LyricsSource>) {
        if let Some(h) = self.provider_fetch_task.take() {
            h.abort();
        }

        let (gen, query_opt, immediate_result, need_fetch) = {
            let Ok(mut store) = self.lyrics_store.lock() else {
                return;
            };
            store.pinned_provider = choice;
            match choice {
                None => {
                    let best = best_available(&store.available);
                    if let Some(ref res) = best {
                        store.active_source = Some(res.source);
                        store.active_score = res.quality_score();
                    }
                    (store.generation, None, best, None)
                }
                Some(src) => {
                    if let Some(existing) = store.available.get(&src).cloned() {
                        store.active_source = Some(src);
                        store.active_score = existing.quality_score();
                        (store.generation, None, Some(existing), None)
                    } else {
                        (store.generation, store.query.clone(), None, Some(src))
                    }
                }
            }
        };

        if let Some(res) = immediate_result {
            let _ = self.event_tx.send(BackendEvent::LyricsUpdated {
                result: res,
                force_replace: true,
            });
            return;
        }

        let Some(src) = need_fetch else {
            return;
        };
        let Some(query) = query_opt else {
            let _ = self
                .event_tx
                .send(BackendEvent::LyricsProviderUnavailable(src));
            return;
        };

        let engine = self.engine.clone();
        let store_arc = self.lyrics_store.clone();
        let tx = self.event_tx.clone();
        self.provider_fetch_task = Some(tokio::spawn(async move {
            match engine.fetch_lyrics_for_provider(&query, src).await {
                Some(res) => {
                    let mut should_emit_lyrics = false;
                    let providers_snapshot = {
                        let Ok(mut store) = store_arc.lock() else {
                            return;
                        };
                        if store.generation != gen {
                            return;
                        }
                        insert_candidate(&mut store.available, res.clone());
                        if store.pinned_provider == Some(src) {
                            store.active_source = Some(res.source);
                            store.active_score = res.quality_score();
                            should_emit_lyrics = true;
                        }
                        snapshot_providers(&store.available)
                    };
                    let _ = tx.send(BackendEvent::LyricsProvidersUpdated(providers_snapshot));
                    if should_emit_lyrics {
                        let _ = tx.send(BackendEvent::LyricsUpdated {
                            result: res,
                            force_replace: true,
                        });
                    }
                }
                None => {
                    let should_notify = {
                        let Ok(mut store) = store_arc.lock() else {
                            return;
                        };
                        if store.generation != gen {
                            return;
                        }
                        if store.pinned_provider == Some(src) {
                            store.pinned_provider = None;
                        }
                        true
                    };
                    if should_notify {
                        let _ = tx.send(BackendEvent::LyricsProviderUnavailable(src));
                    }
                }
            }
        }));
    }

    fn refresh_lyrics(&mut self, source: Option<LyricsSource>) {
        if let Some(h) = self.lyrics_task.take() {
            h.abort();
        }
        if let Some(h) = self.provider_fetch_task.take() {
            h.abort();
        }

        let (gen, query_opt, preferred) = {
            let Ok(store) = self.lyrics_store.lock() else {
                return;
            };
            (store.generation, store.query.clone(), store.preferred_provider)
        };

        let Some(query) = query_opt else {
            return;
        };

        let _ = self.event_tx.send(BackendEvent::LyricsRefreshing(true));

        let engine = self.engine.clone();
        let store_arc = self.lyrics_store.clone();
        let tx = self.event_tx.clone();
        let cache_dir_for_count = self.engine.config().cache_dir.clone();
        let custom_dir_for_count = self.engine.config().custom_lyrics_dir.clone();

        if let Some(src) = source {
            self.provider_fetch_task = Some(tokio::spawn(async move {
                match engine.refresh_lyrics_for_provider(&query, src).await {
                    Some(res) => {
                        let mut should_emit_lyrics = false;
                        let providers_snapshot = {
                            let Ok(mut store) = store_arc.lock() else {
                                return;
                            };
                            if store.generation != gen {
                                return;
                            }
                            store.available.remove(&LyricsSource::Cache);
                            store.available.insert(res.source, res.clone());
                            if store.pinned_provider == Some(src) || store.pinned_provider.is_none()
                            {
                                store.active_source = Some(res.source);
                                store.active_score = res.quality_score();
                                should_emit_lyrics = true;
                            }
                            snapshot_providers(&store.available)
                        };
                        let _ = tx.send(BackendEvent::LyricsProvidersUpdated(providers_snapshot));
                        if should_emit_lyrics {
                            let _ = tx.send(BackendEvent::LyricsUpdated {
                                result: res,
                                force_replace: true,
                            });
                        }
                        let count = count_cache_json_files(cache_dir_for_count.as_deref());
                        let _ = tx.send(BackendEvent::CacheStatus {
                            count,
                            cache_dir: cache_dir_for_count,
                            custom_dir: custom_dir_for_count,
                        });
                    }
                    None => {
                        let is_same_gen = store_arc
                            .lock()
                            .map(|s| s.generation == gen)
                            .unwrap_or(false);
                        if is_same_gen {
                            let _ = tx.send(BackendEvent::LyricsProviderUnavailable(src));
                        }
                    }
                }
                let is_same_gen = store_arc
                    .lock()
                    .map(|s| s.generation == gen)
                    .unwrap_or(false);
                if is_same_gen {
                    let _ = tx.send(BackendEvent::LyricsRefreshing(false));
                }
            }));
            return;
        }

        let mut rx = engine.fetch_lyrics_streaming_all_fresh(query.clone());
        self.lyrics_task = Some(tokio::spawn(async move {
            let mut pref_handle = preferred.map(|pref_src| {
                let eng = engine.clone();
                let q = query.clone();
                tokio::spawn(async move {
                    let res = eng.refresh_lyrics_for_provider(&q, pref_src).await;
                    (pref_src, res)
                })
            });

            let mut refresh_state = RefreshWaterfallState::default();
            let mut stream_closed = false;
            loop {
                if stream_closed && pref_handle.is_none() {
                    break;
                }

                if let Some(ref mut ph) = pref_handle {
                    if !stream_closed {
                        tokio::select! {
                            pref_res = ph => {
                                pref_handle = None;
                                if let Ok((_pref_src, Some(res))) = pref_res {
                                    process_refreshed_lyrics(&store_arc, &tx, gen, res, true, &mut refresh_state);
                                }
                            }
                            maybe_res = rx.recv() => {
                                match maybe_res {
                                    Some(res) => process_refreshed_lyrics(&store_arc, &tx, gen, res, false, &mut refresh_state),
                                    None => stream_closed = true,
                                }
                            }
                        }
                    } else {
                        let pref_res = ph.await;
                        pref_handle = None;
                        if let Ok((_pref_src, Some(res))) = pref_res {
                            process_refreshed_lyrics(&store_arc, &tx, gen, res, true, &mut refresh_state);
                        }
                    }
                } else if !stream_closed {
                    match rx.recv().await {
                        Some(res) => process_refreshed_lyrics(
                            &store_arc,
                            &tx,
                            gen,
                            res,
                            false,
                            &mut refresh_state,
                        ),
                        None => stream_closed = true,
                    }
                }
            }

            let is_same_gen = store_arc
                .lock()
                .map(|s| s.generation == gen)
                .unwrap_or(false);
            if is_same_gen {
                let count = count_cache_json_files(cache_dir_for_count.as_deref());
                let _ = tx.send(BackendEvent::CacheStatus {
                    count,
                    cache_dir: cache_dir_for_count,
                    custom_dir: custom_dir_for_count,
                });
                let _ = tx.send(BackendEvent::LyricsRefreshing(false));
            }
        }));
    }

    /// Handle commands that do not interrupt or alter active audio capture flows.
    /// Returns `Some(cmd)` if the caller still needs to handle `cmd`.
    fn handle_non_capture_command(&mut self, cmd: BackendCommand) -> Option<BackendCommand> {
        match cmd {
            BackendCommand::DeferMidSongReverify => {
                self.defer_mid_song_reverify();
                None
            }
            BackendCommand::SelectLyricsProvider(choice) => {
                self.select_lyrics_provider(choice);
                None
            }
            BackendCommand::SetPreferredProvider(pref) => {
                self.set_preferred_provider(pref);
                None
            }
            BackendCommand::RefreshLyrics { source } => {
                self.refresh_lyrics(source);
                None
            }
            BackendCommand::ReloadConfig(cfg) => {
                self.reload_config(cfg);
                None
            }
            BackendCommand::ClearLyricsCache => {
                self.clear_lyrics_cache();
                None
            }
            BackendCommand::CheckForUpdates { manual } => {
                self.start_update_check(manual);
                None
            }
            BackendCommand::InstallUpdate(rel) => {
                self.start_update_install(rel);
                None
            }
            other => Some(other),
        }
    }

    fn start_update_check(&mut self, manual: bool) {
        if let Some(h) = self.update_task.take() {
            h.abort();
        }
        if manual {
            let _ = self
                .event_tx
                .send(BackendEvent::UpdateStateChanged(UpdateState::Checking));
        }

        let client = self.engine.http_client().clone();
        let tx = self.event_tx.clone();
        let current_version = env!("CARGO_PKG_VERSION");

        self.update_task = Some(tokio::spawn(async move {
            match check_latest_release(&client, current_version).await {
                Ok(UpdateCheckResult::UpdateAvailable(info)) => {
                    let _ = tx.send(BackendEvent::UpdateStateChanged(UpdateState::Available(
                        info,
                    )));
                }
                Ok(UpdateCheckResult::UpToDate { .. }) => {
                    if manual {
                        let _ = tx.send(BackendEvent::UpdateStateChanged(UpdateState::UpToDate));
                    }
                }
                Err(err) => {
                    if manual {
                        let _ = tx.send(BackendEvent::UpdateStateChanged(UpdateState::Error(
                            err.to_string(),
                        )));
                    } else {
                        tracing::debug!("Background update check skipped: {err}");
                    }
                }
            }
        }));
    }

    #[cfg(not(windows))]
    fn start_update_install(&mut self, release: ReleaseInfo) {
        if let Some(h) = self.update_task.take() {
            h.abort();
        }
        open_url_in_browser(&release.html_url);
        let _ = self
            .event_tx
            .send(BackendEvent::UpdateStateChanged(UpdateState::Idle));
    }

    #[cfg(windows)]
    fn start_update_install(&mut self, release: ReleaseInfo) {
        if let Some(h) = self.update_task.take() {
            h.abort();
        }

        let client = self.engine.http_client().clone();
        let tx = self.event_tx.clone();

        self.update_task = Some(tokio::spawn(async move {
            let Some(asset) = release.windows_installer_asset().cloned() else {
                open_url_in_browser(&release.html_url);
                let _ = tx.send(BackendEvent::UpdateStateChanged(UpdateState::Idle));
                return;
            };

            let version = release.version.clone();
            let _ = tx.send(BackendEvent::UpdateStateChanged(UpdateState::Downloading {
                version: version.clone(),
                progress: Some(0.0),
            }));

            let dest_path =
                std::env::temp_dir().join(format!("luckymatch-setup-{version}-x64.exe"));
            let expected_size = (asset.size > 0).then_some(asset.size);
            let mut last_pct: i32 = -1;
            let mut last_sent = Instant::now();

            let download_res = download_asset_to_file(
                &client,
                &asset.download_url,
                &dest_path,
                expected_size,
                |downloaded, total| {
                    let progress = total
                        .filter(|&t| t > 0)
                        .map(|t| (downloaded as f64 / t as f64).clamp(0.0, 1.0) as f32);
                    let pct = progress.map_or(-1, |p| (p * 100.0).floor() as i32);
                    let should_emit =
                        pct != last_pct || last_sent.elapsed() >= Duration::from_millis(120);
                    if should_emit {
                        last_pct = pct;
                        last_sent = Instant::now();
                        let _ = tx.send(BackendEvent::UpdateStateChanged(
                            UpdateState::Downloading {
                                version: version.clone(),
                                progress,
                            },
                        ));
                    }
                },
            )
            .await;

            if let Err(err) = download_res {
                let _ = tx.send(BackendEvent::UpdateStateChanged(UpdateState::Error(
                    err.to_string(),
                )));
                return;
            }

            let _ = tx.send(BackendEvent::UpdateStateChanged(UpdateState::Launching {
                version: version.clone(),
            }));

            let is_installed = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|dir| dir.join("unins000.exe").exists()))
                .unwrap_or(false);

            let mut cmd = std::process::Command::new(&dest_path);
            if is_installed {
                cmd.args(["/SILENT", "/CLOSEAPPLICATIONS", "/NORESTART", "/SP-"]);
            }

            match cmd.spawn() {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::QuitForUpdate);
                }
                Err(err) => {
                    let _ = tx.send(BackendEvent::UpdateStateChanged(UpdateState::Error(
                        format!("Failed to launch installer: {err}"),
                    )));
                }
            }
        }));
    }

    fn schedule_retry_if_active(&mut self, secs: u64) {
        self.next_auto_at = if self.auto_sync && self.current_sig.is_some() && !self.playback_paused
        {
            Some(Instant::now() + Duration::from_secs(secs))
        } else {
            None
        };
    }

    fn set_auto_sync(&mut self, enabled: bool) {
        self.auto_sync = enabled;
        if !self.auto_sync {
            self.next_auto_at = None;
            self.awaiting_next_song = false;
            self.next_song_silence_retry = false;
        } else if self.current_sig.is_some() && !self.playback_paused {
            self.next_auto_at = Some(Instant::now() + Duration::from_secs(AUTO_REVERIFY_SECS));
        }
    }

    fn set_playback_paused(&mut self, paused: bool) {
        self.playback_paused = paused;
        if paused {
            self.next_auto_at = None;
            self.awaiting_next_song = false;
            self.next_song_silence_retry = false;
        } else if self.auto_sync && self.current_sig.is_some() {
            self.next_auto_at = Some(Instant::now() + Duration::from_secs(AUTO_REVERIFY_SECS));
        }
    }

    fn defer_mid_song_reverify(&mut self) {
        if !self.awaiting_next_song {
            self.next_auto_at = None;
        }
    }

    fn handle_matched_track(
        &mut self,
        track: RecognizedTrack,
        is_manual: bool,
        force_resync: bool,
    ) {
        self.awaiting_next_song = false;
        self.next_song_silence_retry = false;
        self.playback_paused = false;

        let sig = TrackSignature::from_track(&track);
        let same_song = self
            .current_sig
            .as_ref()
            .is_some_and(|prev| prev.matches(&sig));
        self.current_sig = Some(sig);

        let album_art = track.recognition.album_art.clone();
        let duration_ms = track.spotify.as_ref().map(|s| s.duration_ms);
        let pos_now = track.clock.position_now();
        let query = track.to_lyrics_query();

        let _ = self.event_tx.send(BackendEvent::TrackMatched {
            track,
            same_song,
            is_manual,
            force_resync,
        });
        let _ = self
            .event_tx
            .send(BackendEvent::StatusChanged(BackendStatus::Idle));

        if !same_song {
            if let Some(h) = self.lyrics_task.take() {
                h.abort();
            }
            if let Some(h) = self.provider_fetch_task.take() {
                h.abort();
            }

            let (gen, preferred) = {
                let mut store = self.lyrics_store.lock().unwrap();
                store.generation = store.generation.wrapping_add(1);
                store.query = Some(query.clone());
                store.available.clear();
                store.pinned_provider = None;
                store.active_source = None;
                store.active_score = 0;
                (store.generation, store.preferred_provider)
            };

            let _ = self
                .event_tx
                .send(BackendEvent::LyricsProvidersUpdated(Vec::new()));

            let mut rx = self.engine.fetch_lyrics_streaming_all(query.clone());
            let engine_for_pref = self.engine.clone();
            let store_arc = self.lyrics_store.clone();
            let tx_l = self.event_tx.clone();
            let cache_dir_for_count = self.engine.config().cache_dir.clone();
            let custom_dir_for_count = self.engine.config().custom_lyrics_dir.clone();

            self.lyrics_task = Some(tokio::spawn(async move {
                let mut pref_handle = preferred.map(|pref_src| {
                    let eng = engine_for_pref.clone();
                    let q = query.clone();
                    tokio::spawn(async move {
                        let res = eng.fetch_lyrics_for_provider(&q, pref_src).await;
                        (pref_src, res)
                    })
                });

                let mut stream_closed = false;
                loop {
                    if stream_closed && pref_handle.is_none() {
                        break;
                    }

                    if let Some(ref mut ph) = pref_handle {
                        if !stream_closed {
                            tokio::select! {
                                pref_res = ph => {
                                    pref_handle = None;
                                    if let Ok((_pref_src, Some(res))) = pref_res {
                                        process_incoming_lyrics(&store_arc, &tx_l, gen, res, true);
                                    }
                                }
                                maybe_res = rx.recv() => {
                                    match maybe_res {
                                        Some(res) => process_incoming_lyrics(&store_arc, &tx_l, gen, res, false),
                                        None => stream_closed = true,
                                    }
                                }
                            }
                        } else {
                            let pref_res = ph.await;
                            pref_handle = None;
                            if let Ok((_pref_src, Some(res))) = pref_res {
                                process_incoming_lyrics(&store_arc, &tx_l, gen, res, true);
                            }
                        }
                    } else if !stream_closed {
                        match rx.recv().await {
                            Some(res) => process_incoming_lyrics(&store_arc, &tx_l, gen, res, false),
                            None => stream_closed = true,
                        }
                    }
                }

                // Refresh cache file count after waterfall completes (in case new cache files were written).
                let count = count_cache_json_files(cache_dir_for_count.as_deref());
                let _ = tx_l.send(BackendEvent::CacheStatus {
                    count,
                    cache_dir: cache_dir_for_count,
                    custom_dir: custom_dir_for_count,
                });
            }));

            if let Some(h) = self.cover_task.take() {
                h.abort();
            }
            if let Some(url) = album_art {
                let engine_c = self.engine.clone();
                let tx_c = self.event_tx.clone();
                self.cover_task = Some(tokio::spawn(async move {
                    if let Some((image, accent_rgb)) = fetch_cover_image(&engine_c, &url).await {
                        let _ = tx_c.send(BackendEvent::CoverLoaded {
                            art_url: url,
                            image,
                            accent_rgb,
                        });
                    }
                }));
            }
        }

        self.next_auto_at = if self.auto_sync {
            let should_schedule = match duration_ms.filter(|&d| d > 0) {
                Some(d) => {
                    let remaining = d as f64 / 1000.0 - pos_now;
                    remaining > AUTO_REVERIFY_SECS as f64 + MID_SONG_REVERIFY_END_MARGIN_SEC
                }
                None => true,
            };
            should_schedule.then(|| Instant::now() + Duration::from_secs(AUTO_REVERIFY_SECS))
        } else {
            None
        };
    }
}

fn process_incoming_lyrics(
    store_arc: &Arc<Mutex<LyricsStore>>,
    tx: &std_mpsc::Sender<BackendEvent>,
    gen: u64,
    res: LyricsResult,
    is_preferred_direct: bool,
) {
    let (providers_snapshot, emit_action) = {
        let Ok(mut store) = store_arc.lock() else {
            return;
        };
        if store.generation != gen {
            return;
        }

        insert_candidate(&mut store.available, res.clone());
        let snapshot = snapshot_providers(&store.available);

        let action = if let Some(pin) = store.pinned_provider {
            if res.source == pin {
                store.active_source = Some(pin);
                store.active_score = res.quality_score();
                Some((res, true))
            } else {
                None
            }
        } else if let Some(pref) = store.preferred_provider {
            if res.source == pref || is_preferred_direct {
                store.active_source = Some(res.source);
                store.active_score = res.quality_score();
                Some((res, true))
            } else if store.active_source != Some(pref) && res.quality_score() > store.active_score
            {
                store.active_source = Some(res.source);
                store.active_score = res.quality_score();
                Some((res, false))
            } else {
                None
            }
        } else if res.quality_score() > store.active_score {
            store.active_source = Some(res.source);
            store.active_score = res.quality_score();
            Some((res, false))
        } else {
            None
        };

        (snapshot, action)
    };

    let _ = tx.send(BackendEvent::LyricsProvidersUpdated(providers_snapshot));
    if let Some((result, force_replace)) = emit_action {
        let _ = tx.send(BackendEvent::LyricsUpdated {
            result,
            force_replace,
        });
    }
}

#[derive(Default)]
struct RefreshWaterfallState {
    got_any_fresh: bool,
    got_preferred_fresh: bool,
    best_refresh_score: u8,
}

fn process_refreshed_lyrics(
    store_arc: &Arc<Mutex<LyricsStore>>,
    tx: &std_mpsc::Sender<BackendEvent>,
    gen: u64,
    res: LyricsResult,
    is_preferred_direct: bool,
    refresh_state: &mut RefreshWaterfallState,
) {
    let (providers_snapshot, emit_result) = {
        let Ok(mut store) = store_arc.lock() else {
            return;
        };
        if store.generation != gen {
            return;
        }

        if !refresh_state.got_any_fresh {
            store.available.remove(&LyricsSource::Cache);
        }
        store.available.insert(res.source, res.clone());
        let snapshot = snapshot_providers(&store.available);

        let score = res.quality_score();
        let should_emit = if let Some(pin) = store.pinned_provider {
            if res.source == pin {
                store.active_source = Some(pin);
                store.active_score = score;
                refresh_state.got_any_fresh = true;
                refresh_state.best_refresh_score = refresh_state.best_refresh_score.max(score);
                true
            } else {
                false
            }
        } else if let Some(pref) = store.preferred_provider {
            if res.source == pref || is_preferred_direct {
                refresh_state.got_preferred_fresh = true;
                refresh_state.got_any_fresh = true;
                refresh_state.best_refresh_score = score;
                store.active_source = Some(res.source);
                store.active_score = score;
                true
            } else if !refresh_state.got_preferred_fresh
                && (!refresh_state.got_any_fresh || score > refresh_state.best_refresh_score)
            {
                refresh_state.got_any_fresh = true;
                refresh_state.best_refresh_score = score;
                store.active_source = Some(res.source);
                store.active_score = score;
                true
            } else {
                false
            }
        } else if !refresh_state.got_any_fresh || score > refresh_state.best_refresh_score {
            refresh_state.got_any_fresh = true;
            refresh_state.best_refresh_score = score;
            store.active_source = Some(res.source);
            store.active_score = score;
            true
        } else {
            false
        };

        (snapshot, should_emit.then_some(res))
    };

    let _ = tx.send(BackendEvent::LyricsProvidersUpdated(providers_snapshot));
    if let Some(result) = emit_result {
        let _ = tx.send(BackendEvent::LyricsUpdated {
            result,
            force_replace: true,
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NextSongMatchAction {
    Accept { force_resync: bool },
    KeepListeningOutro,
}

fn decide_next_song_match(
    same_song: bool,
    measured_pos: f64,
    prev_pos_sec: f64,
    duration_sec: Option<f64>,
) -> NextSongMatchAction {
    if !same_song {
        return NextSongMatchAction::Accept { force_resync: true };
    }
    // Song restarted / repeat-one mode.
    if prev_pos_sec > 35.0 && measured_pos < 25.0 {
        return NextSongMatchAction::Accept { force_resync: true };
    }
    // User seeked back or our clock was far ahead of actual playback.
    if duration_sec.is_some_and(|d| d - measured_pos > 12.0) {
        return NextSongMatchAction::Accept { force_resync: true };
    }
    NextSongMatchAction::KeepListeningOutro
}

enum ProgressiveOutcome {
    Shutdown,
    Cancelled,
    Matched(RecognizedTrack),
    TimedOut { had_non_silent: bool },
    Error(String),
}

async fn run_progressive_identify(state: &mut WorkerState<'_>) -> ProgressiveOutcome {
    'source_restart: loop {
        let capture_source = state.source;
        let started_at = Instant::now();
        let _ = state
            .event_tx
            .send(BackendEvent::StatusChanged(BackendStatus::Capturing {
                source: capture_source,
                started_at,
                duration_sec: None,
            }));

        let mut stream = StreamingCapture::start(
            capture_source,
            PROGRESSIVE_WINDOW_SECONDS,
            Some(state.live_level.clone()),
        );
        let mut checkpoint_idx = 0usize;
        let mut next_check_sec = PROGRESSIVE_CHECKPOINTS[0];
        let mut had_non_silent = false;

        loop {
            if let Some(err) = stream.take_error() {
                stream.stop();
                return ProgressiveOutcome::Error(err);
            }

            if next_check_sec > PROGRESSIVE_MAX_SECONDS
                || started_at.elapsed() > Duration::from_secs_f32(PROGRESSIVE_MAX_SECONDS + 3.0)
            {
                stream.stop();
                return ProgressiveOutcome::TimedOut { had_non_silent };
            }

            if stream.total_received_secs() >= next_check_sec {
                checkpoint_idx += 1;
                if checkpoint_idx < PROGRESSIVE_CHECKPOINTS.len() {
                    next_check_sec = PROGRESSIVE_CHECKPOINTS[checkpoint_idx];
                } else {
                    next_check_sec += PROGRESSIVE_SLIDE_STEP_SECONDS;
                }

                if let Some(clip) = stream.snapshot() {
                    if clip.rms >= SILENCE_RMS_THRESHOLD {
                        had_non_silent = true;
                        let _ = state
                            .event_tx
                            .send(BackendEvent::StatusChanged(BackendStatus::Identifying));

                        let engine_clone = state.engine.clone();
                        let samples = clip.samples_16khz_mono;
                        let capture_start = clip.capture_start;
                        let recog_fut = async move {
                            engine_clone
                                .recognize_pcm_i16(
                                    &samples,
                                    luckymatch_core::audio::TARGET_SAMPLE_RATE,
                                    1,
                                    capture_start,
                                )
                                .await
                        };
                        tokio::pin!(recog_fut);

                        let recog_res = loop {
                            tokio::select! {
                                res = &mut recog_fut => break Some(res),
                                cmd = state.cmd_rx.recv() => {
                                    let Some(cmd) = cmd else {
                                        stream.stop();
                                        return ProgressiveOutcome::Shutdown;
                                    };
                                    let Some(cmd) = state.handle_non_capture_command(cmd) else {
                                        continue;
                                    };
                                    match cmd {
                                        BackendCommand::CancelIdentify => {
                                            stream.stop();
                                            return ProgressiveOutcome::Cancelled;
                                        }
                                        BackendCommand::SetSource(s) => {
                                            state.source = s;
                                            stream.stop();
                                            continue 'source_restart;
                                        }
                                        BackendCommand::SetAutoSync(e) => state.set_auto_sync(e),
                                        BackendCommand::SetPlaybackPaused(p) => {
                                            state.set_playback_paused(p);
                                        }
                                        BackendCommand::IdentifyNow
                                        | BackendCommand::IdentifyNextSong { .. } => {}
                                        BackendCommand::Shutdown => {
                                            stream.stop();
                                            return ProgressiveOutcome::Shutdown;
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        };

                        if let Some(res) = recog_res {
                            match res {
                                Ok(Some(track)) => {
                                    stream.stop();
                                    return ProgressiveOutcome::Matched(track);
                                }
                                Ok(None) => {
                                    let _ = state.event_tx.send(BackendEvent::StatusChanged(
                                        BackendStatus::Capturing {
                                            source: capture_source,
                                            started_at,
                                            duration_sec: None,
                                        },
                                    ));
                                }
                                Err(err) => {
                                    stream.stop();
                                    return ProgressiveOutcome::Error(err.to_string());
                                }
                            }
                        }
                    }
                }
            }

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                cmd = state.cmd_rx.recv() => {
                    let Some(cmd) = cmd else {
                        stream.stop();
                        return ProgressiveOutcome::Shutdown;
                    };
                    let Some(cmd) = state.handle_non_capture_command(cmd) else {
                        continue;
                    };
                    match cmd {
                        BackendCommand::CancelIdentify => {
                            stream.stop();
                            return ProgressiveOutcome::Cancelled;
                        }
                        BackendCommand::SetSource(s) => {
                            state.source = s;
                            stream.stop();
                            continue 'source_restart;
                        }
                        BackendCommand::SetAutoSync(e) => state.set_auto_sync(e),
                        BackendCommand::SetPlaybackPaused(p) => {
                            state.set_playback_paused(p);
                        }
                        BackendCommand::IdentifyNow
                        | BackendCommand::IdentifyNextSong { .. } => {}
                        BackendCommand::Shutdown => {
                            stream.stop();
                            return ProgressiveOutcome::Shutdown;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

enum NextSongOutcome {
    Shutdown,
    Cancelled,
    PromoteToManual,
    Matched {
        track: RecognizedTrack,
        force_resync: bool,
    },
    TimedOut {
        had_non_silent: bool,
    },
    Error(String),
}

async fn run_next_song_identify(
    state: &mut WorkerState<'_>,
    prev_pos_sec: f64,
    duration_sec: Option<f64>,
    silence_timeout_sec: f32,
) -> NextSongOutcome {
    'source_restart: loop {
        let capture_source = state.source;
        let started_at = Instant::now();
        let _ = state
            .event_tx
            .send(BackendEvent::StatusChanged(BackendStatus::Capturing {
                source: capture_source,
                started_at,
                duration_sec: None,
            }));

        let mut stream = StreamingCapture::start(
            capture_source,
            PROGRESSIVE_WINDOW_SECONDS,
            Some(state.live_level.clone()),
        );
        let mut checkpoint_idx = 0usize;
        let mut next_check_sec = PROGRESSIVE_CHECKPOINTS[0];
        let mut had_non_silent = false;

        loop {
            if let Some(err) = stream.take_error() {
                stream.stop();
                return NextSongOutcome::Error(err);
            }

            let live_level = f32::from_bits(state.live_level.load(Ordering::Relaxed));
            if live_level >= NEXT_SONG_AUDIO_LEVEL_THRESHOLD {
                had_non_silent = true;
            }

            if !had_non_silent && started_at.elapsed() >= Duration::from_secs_f32(silence_timeout_sec)
            {
                stream.stop();
                return NextSongOutcome::TimedOut {
                    had_non_silent: false,
                };
            }

            if next_check_sec > PROGRESSIVE_MAX_SECONDS
                || started_at.elapsed() > Duration::from_secs_f32(PROGRESSIVE_MAX_SECONDS + 3.0)
            {
                stream.stop();
                return NextSongOutcome::TimedOut { had_non_silent };
            }

            if stream.total_received_secs() >= next_check_sec {
                checkpoint_idx += 1;
                if checkpoint_idx < PROGRESSIVE_CHECKPOINTS.len() {
                    next_check_sec = PROGRESSIVE_CHECKPOINTS[checkpoint_idx];
                } else {
                    next_check_sec += PROGRESSIVE_SLIDE_STEP_SECONDS;
                }

                if let Some(clip) = stream.snapshot() {
                    if clip.rms >= SILENCE_RMS_THRESHOLD {
                        had_non_silent = true;
                        let _ = state
                            .event_tx
                            .send(BackendEvent::StatusChanged(BackendStatus::Identifying));

                        let engine_clone = state.engine.clone();
                        let samples = clip.samples_16khz_mono;
                        let capture_start = clip.capture_start;
                        let recog_fut = async move {
                            engine_clone
                                .recognize_pcm_i16(
                                    &samples,
                                    luckymatch_core::audio::TARGET_SAMPLE_RATE,
                                    1,
                                    capture_start,
                                )
                                .await
                        };
                        tokio::pin!(recog_fut);

                        let recog_res = loop {
                            tokio::select! {
                                res = &mut recog_fut => break Some(res),
                                cmd = state.cmd_rx.recv() => {
                                    let Some(cmd) = cmd else {
                                        stream.stop();
                                        return NextSongOutcome::Shutdown;
                                    };
                                    let Some(cmd) = state.handle_non_capture_command(cmd) else {
                                        continue;
                                    };
                                    match cmd {
                                        BackendCommand::CancelIdentify => {
                                            stream.stop();
                                            return NextSongOutcome::Cancelled;
                                        }
                                        BackendCommand::SetAutoSync(false) => {
                                            state.set_auto_sync(false);
                                            stream.stop();
                                            return NextSongOutcome::Cancelled;
                                        }
                                        BackendCommand::SetPlaybackPaused(true) => {
                                            state.set_playback_paused(true);
                                            stream.stop();
                                            return NextSongOutcome::Cancelled;
                                        }
                                        BackendCommand::IdentifyNow => {
                                            stream.stop();
                                            return NextSongOutcome::PromoteToManual;
                                        }
                                        BackendCommand::SetSource(s) => {
                                            state.source = s;
                                            stream.stop();
                                            continue 'source_restart;
                                        }
                                        BackendCommand::SetAutoSync(true) => {
                                            state.auto_sync = true;
                                        }
                                        BackendCommand::SetPlaybackPaused(false) => {
                                            state.playback_paused = false;
                                        }
                                        BackendCommand::IdentifyNextSong { .. } => {}
                                        BackendCommand::Shutdown => {
                                            stream.stop();
                                            return NextSongOutcome::Shutdown;
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        };

                        if let Some(res) = recog_res {
                            match res {
                                Ok(Some(track)) => {
                                    let sig = TrackSignature::from_track(&track);
                                    let same_song = state
                                        .current_sig
                                        .as_ref()
                                        .is_some_and(|prev| prev.matches(&sig));
                                    let measured_pos = track.clock.position_now();
                                    match decide_next_song_match(
                                        same_song,
                                        measured_pos,
                                        prev_pos_sec,
                                        duration_sec,
                                    ) {
                                        NextSongMatchAction::Accept { force_resync } => {
                                            stream.stop();
                                            return NextSongOutcome::Matched {
                                                track,
                                                force_resync,
                                            };
                                        }
                                        NextSongMatchAction::KeepListeningOutro => {
                                            let _ = state.event_tx.send(
                                                BackendEvent::StatusChanged(
                                                    BackendStatus::Capturing {
                                                        source: capture_source,
                                                        started_at,
                                                        duration_sec: None,
                                                    },
                                                ),
                                            );
                                        }
                                    }
                                }
                                Ok(None) => {
                                    let _ = state.event_tx.send(BackendEvent::StatusChanged(
                                        BackendStatus::Capturing {
                                            source: capture_source,
                                            started_at,
                                            duration_sec: None,
                                        },
                                    ));
                                }
                                Err(err) => {
                                    stream.stop();
                                    return NextSongOutcome::Error(err.to_string());
                                }
                            }
                        }
                    }
                }
            }

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                cmd = state.cmd_rx.recv() => {
                    let Some(cmd) = cmd else {
                        stream.stop();
                        return NextSongOutcome::Shutdown;
                    };
                    let Some(cmd) = state.handle_non_capture_command(cmd) else {
                        continue;
                    };
                    match cmd {
                        BackendCommand::CancelIdentify => {
                            stream.stop();
                            return NextSongOutcome::Cancelled;
                        }
                        BackendCommand::SetAutoSync(false) => {
                            state.set_auto_sync(false);
                            stream.stop();
                            return NextSongOutcome::Cancelled;
                        }
                        BackendCommand::SetPlaybackPaused(true) => {
                            state.set_playback_paused(true);
                            stream.stop();
                            return NextSongOutcome::Cancelled;
                        }
                        BackendCommand::IdentifyNow => {
                            stream.stop();
                            return NextSongOutcome::PromoteToManual;
                        }
                        BackendCommand::SetSource(s) => {
                            state.source = s;
                            stream.stop();
                            continue 'source_restart;
                        }
                        BackendCommand::SetAutoSync(true) => {
                            state.auto_sync = true;
                        }
                        BackendCommand::SetPlaybackPaused(false) => {
                            state.playback_paused = false;
                        }
                        BackendCommand::IdentifyNextSong { .. } => {}
                        BackendCommand::Shutdown => {
                            stream.stop();
                            return NextSongOutcome::Shutdown;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

enum AutoSyncOutcome {
    Shutdown,
    Cancelled,
    PromoteToManual,
    PromoteToNextSong {
        prev_pos_sec: f64,
        duration_sec: Option<f64>,
    },
    Continue,
}

async fn run_auto_sync_identify(state: &mut WorkerState<'_>) -> AutoSyncOutcome {
    let source = state.source;
    let _ = state
        .event_tx
        .send(BackendEvent::StatusChanged(BackendStatus::Capturing {
            source,
            started_at: Instant::now(),
            duration_sec: Some(AUTO_SYNC_CAPTURE_SECONDS),
        }));

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_clone = cancel.clone();
    let level_clone = state.live_level.clone();
    let mut capture_handle = tokio::task::spawn_blocking(move || {
        capture_clip(source, AUTO_SYNC_CAPTURE_SECONDS, &cancel_clone, Some(level_clone))
    });

    let mut cancelled = false;
    let mut promote_manual = false;
    let mut promote_next_song: Option<(f64, Option<f64>)> = None;
    let join_res = loop {
        tokio::select! {
            res = &mut capture_handle => break res,
            cmd = state.cmd_rx.recv() => {
                let Some(cmd) = cmd else {
                    cancel.store(true, Ordering::Relaxed);
                    let _ = capture_handle.await;
                    return AutoSyncOutcome::Shutdown;
                };
                let Some(cmd) = state.handle_non_capture_command(cmd) else {
                    continue;
                };
                match cmd {
                    BackendCommand::CancelIdentify => {
                        cancelled = true;
                        cancel.store(true, Ordering::Relaxed);
                    }
                    BackendCommand::IdentifyNow => {
                        promote_manual = true;
                        cancel.store(true, Ordering::Relaxed);
                    }
                    BackendCommand::IdentifyNextSong { prev_pos_sec, duration_sec } => {
                        if state.auto_sync && !state.playback_paused {
                            promote_next_song = Some((prev_pos_sec, duration_sec));
                            cancel.store(true, Ordering::Relaxed);
                        }
                    }
                    BackendCommand::SetSource(s) => {
                        state.source = s;
                        cancelled = true;
                        cancel.store(true, Ordering::Relaxed);
                    }
                    BackendCommand::SetAutoSync(enabled) => {
                        state.set_auto_sync(enabled);
                        if !enabled {
                            cancelled = true;
                            cancel.store(true, Ordering::Relaxed);
                        }
                    }
                    BackendCommand::SetPlaybackPaused(paused) => {
                        state.set_playback_paused(paused);
                        if paused {
                            cancelled = true;
                            cancel.store(true, Ordering::Relaxed);
                        }
                    }
                    BackendCommand::Shutdown => {
                        cancel.store(true, Ordering::Relaxed);
                        let _ = capture_handle.await;
                        return AutoSyncOutcome::Shutdown;
                    }
                    _ => {}
                }
            }
        }
    };

    if promote_manual {
        return AutoSyncOutcome::PromoteToManual;
    }
    if let Some((prev_pos_sec, duration_sec)) = promote_next_song {
        return AutoSyncOutcome::PromoteToNextSong {
            prev_pos_sec,
            duration_sec,
        };
    }
    if cancelled {
        let _ = state
            .event_tx
            .send(BackendEvent::StatusChanged(BackendStatus::Idle));
        return AutoSyncOutcome::Cancelled;
    }

    let clip = match join_res {
        Ok(Ok(Some(c))) => c,
        Ok(Ok(None)) => {
            let _ = state
                .event_tx
                .send(BackendEvent::StatusChanged(BackendStatus::SilentAudio));
            state.schedule_retry_if_active(12);
            return AutoSyncOutcome::Continue;
        }
        Ok(Err(err)) => {
            let _ = state
                .event_tx
                .send(BackendEvent::StatusChanged(BackendStatus::Error(err.to_string())));
            state.schedule_retry_if_active(15);
            return AutoSyncOutcome::Continue;
        }
        Err(err) => {
            let _ = state
                .event_tx
                .send(BackendEvent::StatusChanged(BackendStatus::Error(err.to_string())));
            state.schedule_retry_if_active(15);
            return AutoSyncOutcome::Continue;
        }
    };

    if clip.rms < SILENCE_RMS_THRESHOLD {
        let _ = state
            .event_tx
            .send(BackendEvent::StatusChanged(BackendStatus::SilentAudio));
        state.schedule_retry_if_active(12);
        return AutoSyncOutcome::Continue;
    }

    let _ = state
        .event_tx
        .send(BackendEvent::StatusChanged(BackendStatus::Identifying));

    let engine_clone = state.engine.clone();
    let samples = clip.samples_16khz_mono;
    let capture_start = clip.capture_start;
    let recog_fut = async move {
        engine_clone
            .recognize_pcm_i16(
                &samples,
                luckymatch_core::audio::TARGET_SAMPLE_RATE,
                1,
                capture_start,
            )
            .await
    };
    tokio::pin!(recog_fut);

    let recog_res = loop {
        tokio::select! {
            res = &mut recog_fut => break res,
            cmd = state.cmd_rx.recv() => {
                let Some(cmd) = cmd else {
                    return AutoSyncOutcome::Shutdown;
                };
                let Some(cmd) = state.handle_non_capture_command(cmd) else {
                    continue;
                };
                match cmd {
                    BackendCommand::CancelIdentify => {
                        let _ = state
                            .event_tx
                            .send(BackendEvent::StatusChanged(BackendStatus::Idle));
                        return AutoSyncOutcome::Cancelled;
                    }
                    BackendCommand::IdentifyNow => return AutoSyncOutcome::PromoteToManual,
                    BackendCommand::IdentifyNextSong { prev_pos_sec, duration_sec } => {
                        if state.auto_sync && !state.playback_paused {
                            return AutoSyncOutcome::PromoteToNextSong {
                                prev_pos_sec,
                                duration_sec,
                            };
                        }
                    }
                    BackendCommand::SetSource(s) => state.source = s,
                    BackendCommand::SetAutoSync(e) => {
                        state.set_auto_sync(e);
                        if !e {
                            let _ = state
                                .event_tx
                                .send(BackendEvent::StatusChanged(BackendStatus::Idle));
                            return AutoSyncOutcome::Cancelled;
                        }
                    }
                    BackendCommand::SetPlaybackPaused(p) => {
                        state.set_playback_paused(p);
                        if p {
                            let _ = state
                                .event_tx
                                .send(BackendEvent::StatusChanged(BackendStatus::Idle));
                            return AutoSyncOutcome::Cancelled;
                        }
                    }
                    BackendCommand::Shutdown => return AutoSyncOutcome::Shutdown,
                    _ => {}
                }
            }
        }
    };

    match recog_res {
        Ok(Some(track)) => {
            state.handle_matched_track(track, false, false);
        }
        Ok(None) => {
            let _ = state
                .event_tx
                .send(BackendEvent::StatusChanged(BackendStatus::NoMatch));
            state.schedule_retry_if_active(12);
        }
        Err(err) => {
            let _ = state
                .event_tx
                .send(BackendEvent::StatusChanged(BackendStatus::Error(err.to_string())));
            state.schedule_retry_if_active(15);
        }
    }

    AutoSyncOutcome::Continue
}

#[derive(Debug, Clone, Copy)]
enum IdentifyMode {
    Manual,
    MidSongAuto,
    NextSong {
        prev_pos_sec: f64,
        duration_sec: Option<f64>,
        silence_timeout_sec: f32,
    },
}

async fn worker_loop(
    mut cmd_rx: tokio_mpsc::UnboundedReceiver<BackendCommand>,
    event_tx: std_mpsc::Sender<BackendEvent>,
    live_level: Arc<AtomicU32>,
    initial_source: CaptureSource,
    initial_auto_sync: bool,
    initial_preferred_provider: Option<LyricsSource>,
) {
    let loaded_cfg = load_desktop_config();
    let engine = match LuckyMatchEngine::new(loaded_cfg.resolved) {
        Ok(e) => e,
        Err(err) => {
            let _ = event_tx.send(BackendEvent::StatusChanged(BackendStatus::Error(
                err.to_string(),
            )));
            return;
        }
    };

    let lyrics_store = Arc::new(Mutex::new(LyricsStore {
        preferred_provider: initial_preferred_provider.filter(|&s| s != LyricsSource::Cache),
        ..Default::default()
    }));

    let mut state = WorkerState {
        engine,
        explicit_cache_dir: loaded_cfg.explicit_cache_dir,
        explicit_custom_dir: loaded_cfg.explicit_custom_dir,
        cmd_rx: &mut cmd_rx,
        event_tx: &event_tx,
        live_level: &live_level,
        source: initial_source,
        auto_sync: initial_auto_sync,
        playback_paused: false,
        awaiting_next_song: false,
        next_song_prev_pos_sec: 0.0,
        next_song_duration_sec: None,
        next_song_silence_retry: false,
        current_sig: None,
        lyrics_store,
        lyrics_task: None,
        provider_fetch_task: None,
        cover_task: None,
        update_task: None,
        // Wait for the user's first tap/R on launch; auto-sync starts once a track has been matched.
        next_auto_at: None,
    };

    let _ = state
        .event_tx
        .send(BackendEvent::ConfigLoaded(state.engine.config().clone()));
    state.emit_cache_status();
    state.start_update_check(false);

    loop {
        let sleep_dur = match state.next_auto_at {
            Some(at) if state.auto_sync && !state.playback_paused => at
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(250)),
            _ => Duration::from_millis(250),
        };

        let mut mode: Option<IdentifyMode> = None;
        tokio::select! {
            cmd = state.cmd_rx.recv() => {
                let Some(cmd) = cmd else { break };
                let Some(cmd) = state.handle_non_capture_command(cmd) else {
                    continue;
                };
                match cmd {
                    BackendCommand::IdentifyNow => {
                        state.awaiting_next_song = false;
                        state.next_song_silence_retry = false;
                        mode = Some(IdentifyMode::Manual);
                    }
                    BackendCommand::IdentifyNextSong { prev_pos_sec, duration_sec } => {
                        if state.auto_sync && !state.playback_paused {
                            state.awaiting_next_song = true;
                            state.next_song_prev_pos_sec = prev_pos_sec;
                            state.next_song_duration_sec = duration_sec;
                            state.next_song_silence_retry = false;
                            mode = Some(IdentifyMode::NextSong {
                                prev_pos_sec,
                                duration_sec,
                                silence_timeout_sec: NEXT_SONG_INITIAL_SILENCE_TIMEOUT_SEC,
                            });
                        }
                    }
                    BackendCommand::CancelIdentify => {
                        state.awaiting_next_song = false;
                        state.next_song_silence_retry = false;
                        let _ = state.event_tx.send(BackendEvent::StatusChanged(BackendStatus::Idle));
                    }
                    BackendCommand::SetSource(s) => state.source = s,
                    BackendCommand::SetAutoSync(enabled) => state.set_auto_sync(enabled),
                    BackendCommand::SetPlaybackPaused(paused) => state.set_playback_paused(paused),
                    BackendCommand::Shutdown => break,
                    _ => {}
                }
            }
            _ = tokio::time::sleep(sleep_dur) => {
                if state.auto_sync
                    && !state.playback_paused
                    && state.next_auto_at.is_some_and(|at| Instant::now() >= at)
                {
                    if state.awaiting_next_song {
                        mode = Some(IdentifyMode::NextSong {
                            prev_pos_sec: state.next_song_prev_pos_sec,
                            duration_sec: state.next_song_duration_sec,
                            silence_timeout_sec: if state.next_song_silence_retry {
                                NEXT_SONG_RETRY_SILENCE_TIMEOUT_SEC
                            } else {
                                NEXT_SONG_INITIAL_SILENCE_TIMEOUT_SEC
                            },
                        });
                    } else {
                        mode = Some(IdentifyMode::MidSongAuto);
                    }
                }
            }
        }

        if mode.is_none() {
            continue;
        }

        // Drain queued commands before starting capture.
        while let Ok(cmd) = state.cmd_rx.try_recv() {
            let Some(cmd) = state.handle_non_capture_command(cmd) else {
                continue;
            };
            match cmd {
                BackendCommand::IdentifyNow => {
                    state.awaiting_next_song = false;
                    state.next_song_silence_retry = false;
                    mode = Some(IdentifyMode::Manual);
                }
                BackendCommand::IdentifyNextSong {
                    prev_pos_sec,
                    duration_sec,
                } => {
                    if !matches!(mode, Some(IdentifyMode::Manual))
                        && state.auto_sync
                        && !state.playback_paused
                    {
                        state.awaiting_next_song = true;
                        state.next_song_prev_pos_sec = prev_pos_sec;
                        state.next_song_duration_sec = duration_sec;
                        state.next_song_silence_retry = false;
                        mode = Some(IdentifyMode::NextSong {
                            prev_pos_sec,
                            duration_sec,
                            silence_timeout_sec: NEXT_SONG_INITIAL_SILENCE_TIMEOUT_SEC,
                        });
                    }
                }
                BackendCommand::CancelIdentify => {
                    state.awaiting_next_song = false;
                    state.next_song_silence_retry = false;
                    mode = None;
                    let _ = state
                        .event_tx
                        .send(BackendEvent::StatusChanged(BackendStatus::Idle));
                }
                BackendCommand::SetSource(s) => state.source = s,
                BackendCommand::SetAutoSync(enabled) => {
                    state.set_auto_sync(enabled);
                    if !enabled && !matches!(mode, Some(IdentifyMode::Manual)) {
                        mode = None;
                    }
                }
                BackendCommand::SetPlaybackPaused(paused) => {
                    state.set_playback_paused(paused);
                    if paused && !matches!(mode, Some(IdentifyMode::Manual)) {
                        mode = None;
                    }
                }
                BackendCommand::Shutdown => return,
                _ => {}
            }
        }

        let Some(active_mode) = mode else {
            continue;
        };

        let mut run_manual = matches!(active_mode, IdentifyMode::Manual);
        let mut next_song_params = match active_mode {
            IdentifyMode::NextSong {
                prev_pos_sec,
                duration_sec,
                silence_timeout_sec,
            } => Some((prev_pos_sec, duration_sec, silence_timeout_sec)),
            _ => None,
        };

        if matches!(active_mode, IdentifyMode::MidSongAuto) {
            match run_auto_sync_identify(&mut state).await {
                AutoSyncOutcome::Shutdown => return,
                AutoSyncOutcome::Cancelled | AutoSyncOutcome::Continue => continue,
                AutoSyncOutcome::PromoteToManual => {
                    run_manual = true;
                }
                AutoSyncOutcome::PromoteToNextSong {
                    prev_pos_sec,
                    duration_sec,
                } => {
                    state.awaiting_next_song = true;
                    state.next_song_prev_pos_sec = prev_pos_sec;
                    state.next_song_duration_sec = duration_sec;
                    state.next_song_silence_retry = false;
                    next_song_params = Some((
                        prev_pos_sec,
                        duration_sec,
                        NEXT_SONG_INITIAL_SILENCE_TIMEOUT_SEC,
                    ));
                }
            }
        }

        if let Some((prev_pos_sec, duration_sec, silence_timeout_sec)) = next_song_params {
            match run_next_song_identify(&mut state, prev_pos_sec, duration_sec, silence_timeout_sec)
                .await
            {
                NextSongOutcome::Shutdown => return,
                NextSongOutcome::Cancelled => {
                    state.awaiting_next_song = false;
                    state.next_song_silence_retry = false;
                    let _ = state
                        .event_tx
                        .send(BackendEvent::StatusChanged(BackendStatus::Idle));
                    if state.auto_sync && !state.playback_paused {
                        state.schedule_retry_if_active(AUTO_REVERIFY_SECS);
                    }
                    continue;
                }
                NextSongOutcome::PromoteToManual => {
                    state.awaiting_next_song = false;
                    state.next_song_silence_retry = false;
                    run_manual = true;
                }
                NextSongOutcome::Matched {
                    track,
                    force_resync,
                } => {
                    state.handle_matched_track(track, false, force_resync);
                    continue;
                }
                NextSongOutcome::TimedOut { had_non_silent } => {
                    if had_non_silent {
                        state.next_song_silence_retry = false;
                        let _ = state
                            .event_tx
                            .send(BackendEvent::StatusChanged(BackendStatus::NoMatch));
                        state.schedule_retry_if_active(NEXT_SONG_NO_MATCH_RETRY_SECS);
                    } else {
                        state.next_song_silence_retry = true;
                        let _ = state
                            .event_tx
                            .send(BackendEvent::StatusChanged(BackendStatus::SilentAudio));
                        state.schedule_retry_if_active(NEXT_SONG_SILENT_RETRY_SECS);
                    }
                    continue;
                }
                NextSongOutcome::Error(err) => {
                    let _ = state
                        .event_tx
                        .send(BackendEvent::StatusChanged(BackendStatus::Error(err)));
                    state.schedule_retry_if_active(15);
                    continue;
                }
            }
        }

        if !run_manual {
            continue;
        }

        match run_progressive_identify(&mut state).await {
            ProgressiveOutcome::Shutdown => return,
            ProgressiveOutcome::Cancelled => {
                let _ = state
                    .event_tx
                    .send(BackendEvent::StatusChanged(BackendStatus::Idle));
                state.schedule_retry_if_active(AUTO_REVERIFY_SECS);
            }
            ProgressiveOutcome::Matched(track) => {
                state.handle_matched_track(track, true, true);
            }
            ProgressiveOutcome::TimedOut { had_non_silent } => {
                let status = if had_non_silent {
                    BackendStatus::NoMatch
                } else {
                    BackendStatus::SilentAudio
                };
                let _ = state.event_tx.send(BackendEvent::StatusChanged(status));
                state.schedule_retry_if_active(12);
            }
            ProgressiveOutcome::Error(err) => {
                let _ = state
                    .event_tx
                    .send(BackendEvent::StatusChanged(BackendStatus::Error(err)));
                state.schedule_retry_if_active(15);
            }
        }
    }
}

async fn fetch_cover_image(
    engine: &LuckyMatchEngine,
    url: &str,
) -> Option<(Arc<RenderImage>, (u8, u8, u8))> {
    let bytes = engine.fetch_bytes(url).await.ok()?;
    tokio::task::spawn_blocking(move || decode_bgra_and_accent(&bytes))
        .await
        .ok()?
}

pub(crate) fn decode_bgra_image(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut rgba = image::load_from_memory(bytes).ok()?.into_rgba8();
    // GPUI DirectX renderer expects BGRA pixels.
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let frame = Frame::new(rgba);
    Some(Arc::new(RenderImage::new(SmallVec::from_elem(frame, 1))))
}

fn decode_bgra_and_accent(bytes: &[u8]) -> Option<(Arc<RenderImage>, (u8, u8, u8))> {
    let mut rgba = image::load_from_memory(bytes).ok()?.into_rgba8();
    let accent = extract_accent_rgb(&rgba);

    // GPUI DirectX renderer expects BGRA pixels.
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }

    let frame = Frame::new(rgba);
    let render_img = Arc::new(RenderImage::new(SmallVec::from_elem(frame, 1)));
    Some((render_img, accent))
}

fn extract_accent_rgb(rgba: &image::RgbaImage) -> (u8, u8, u8) {
    let mut r_sum = 0u64;
    let mut g_sum = 0u64;
    let mut b_sum = 0u64;
    let mut count = 0u64;

    let raw = rgba.as_raw();
    for pixel in raw.chunks_exact(16) {
        let (r, g, b, a) = (pixel[0], pixel[1], pixel[2], pixel[3]);
        if a < 128 {
            continue;
        }
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let sat = max_c - min_c;
        if max_c < 45 || min_c > 220 || sat < 28 {
            continue;
        }
        r_sum += r as u64;
        g_sum += g as u64;
        b_sum += b as u64;
        count += 1;
    }

    if count == 0 {
        return (56, 189, 248);
    }

    let r = ((r_sum / count) as u8).clamp(40, 235);
    let g = ((g_sum / count) as u8).clamp(40, 235);
    let b = ((b_sum / count) as u8).clamp(40, 235);
    (r, g, b)
}

fn open_url_in_browser(url: &str) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luckymatch_core::LyricsDocument;

    fn dummy_result(source: LyricsSource, kind: LyricsKind) -> LyricsResult {
        LyricsResult {
            document: LyricsDocument {
                kind,
                lines: Vec::new(),
                song_writers: Vec::new(),
            },
            source,
            duration_ms: None,
            from_cache: false,
        }
    }

    #[test]
    fn next_song_match_decision_handles_new_repeat_seek_and_outro() {
        assert_eq!(
            decide_next_song_match(false, 12.0, 200.0, Some(200.0)),
            NextSongMatchAction::Accept { force_resync: true }
        );
        // Same song restarted (repeat-one).
        assert_eq!(
            decide_next_song_match(true, 8.0, 195.0, Some(200.0)),
            NextSongMatchAction::Accept { force_resync: true }
        );
        // Same song seeked back / clock was ahead.
        assert_eq!(
            decide_next_song_match(true, 120.0, 201.5, Some(200.0)),
            NextSongMatchAction::Accept { force_resync: true }
        );
        // Still in outro of finishing song.
        assert_eq!(
            decide_next_song_match(true, 195.0, 201.5, Some(200.0)),
            NextSongMatchAction::KeepListeningOutro
        );
        // Same song near end without duration metadata keeps listening for next track.
        assert_eq!(
            decide_next_song_match(true, 195.0, 201.5, None),
            NextSongMatchAction::KeepListeningOutro
        );
    }

    #[test]
    fn cache_count_and_clear_only_touch_json_files() {
        let dir = std::env::temp_dir().join(format!("luckymatch_cache_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("song1.json"), "{}").unwrap();
        std::fs::write(dir.join("song2.JSON"), "{}").unwrap();
        std::fs::write(dir.join("keep.txt"), "keep").unwrap();

        assert_eq!(count_cache_json_files(Some(&dir)), 2);
        let remaining = clear_cache_json_files(Some(&dir));
        assert_eq!(remaining, 0);
        assert!(dir.join("keep.txt").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn best_available_picks_highest_quality_and_respects_preferred_provider() {
        let mut map = HashMap::new();
        insert_candidate(&mut map, dummy_result(LyricsSource::NetEase, LyricsKind::Syllable));
        insert_candidate(&mut map, dummy_result(LyricsSource::SpicyLyrics, LyricsKind::Line));
        insert_candidate(&mut map, dummy_result(LyricsSource::LrcLib, LyricsKind::Line));

        let best = best_available(&map).expect("best available");
        assert_eq!(best.source, LyricsSource::NetEase);
        assert_eq!(best.document.kind, LyricsKind::Syllable);

        let snap = snapshot_providers(&map);
        assert_eq!(
            snap,
            vec![
                (LyricsSource::SpicyLyrics, LyricsKind::Line),
                (LyricsSource::NetEase, LyricsKind::Syllable),
                (LyricsSource::LrcLib, LyricsKind::Line),
            ]
        );
    }

    #[test]
    fn process_incoming_lyrics_prefers_configured_provider_with_auto_fallback() {
        let store = Arc::new(Mutex::new(LyricsStore {
            generation: 1,
            preferred_provider: Some(LyricsSource::SpicyLyrics),
            ..Default::default()
        }));
        let (tx, rx) = std_mpsc::channel();

        // NetEase Syllable arrives first -> applied as temporary fallback.
        process_incoming_lyrics(
            &store,
            &tx,
            1,
            dummy_result(LyricsSource::NetEase, LyricsKind::Syllable),
            false,
        );
        // Spicy Lyrics Line (lower score) arrives second -> force replaces because it is preferred!
        process_incoming_lyrics(
            &store,
            &tx,
            1,
            dummy_result(LyricsSource::SpicyLyrics, LyricsKind::Line),
            true,
        );

        let mut updated = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if let BackendEvent::LyricsUpdated {
                result,
                force_replace,
            } = ev
            {
                updated.push((result.source, force_replace));
            }
        }
        assert_eq!(
            updated,
            vec![
                (LyricsSource::NetEase, false),
                (LyricsSource::SpicyLyrics, true),
            ]
        );
    }

    #[test]
    fn cached_spicy_lyrics_populates_spicy_slot_and_refresh_replaces_with_live() {
        let store = Arc::new(Mutex::new(LyricsStore {
            generation: 1,
            ..Default::default()
        }));
        let (tx, rx) = std_mpsc::channel();

        let mut cached_spicy = dummy_result(LyricsSource::SpicyLyrics, LyricsKind::Syllable);
        cached_spicy.from_cache = true;
        process_incoming_lyrics(&store, &tx, 1, cached_spicy, false);

        {
            let guard = store.lock().unwrap();
            assert!(guard.available.contains_key(&LyricsSource::SpicyLyrics));
            assert!(!guard.available.contains_key(&LyricsSource::Cache));
            assert_eq!(guard.active_source, Some(LyricsSource::SpicyLyrics));
        }

        let mut fresh_state = RefreshWaterfallState::default();
        let fresh_spicy = dummy_result(LyricsSource::SpicyLyrics, LyricsKind::Syllable);
        process_refreshed_lyrics(&store, &tx, 1, fresh_spicy, false, &mut fresh_state);

        let mut events = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if let BackendEvent::LyricsUpdated {
                result,
                force_replace,
            } = ev
            {
                events.push((result.source, result.from_cache, force_replace));
            }
        }
        assert_eq!(
            events,
            vec![
                (LyricsSource::SpicyLyrics, true, false),
                (LyricsSource::SpicyLyrics, false, true),
            ]
        );
    }
}
