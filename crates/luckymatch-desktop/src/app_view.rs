use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    div, img, linear_color_stop, linear_gradient, prelude::*, px, relative, rgb, rgba, size,
    Context, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton, ObjectFit, Render,
    RenderImage, Rgba, SharedString, Task, Window,
};
use luckymatch_core::{
    compute_song_end_trigger_sec, evaluate_lyrics_with_config, LuckyMatchConfig, LyricsKind,
    LyricsResult, LyricsSource, PlaybackClock, RecognizedTrack, ReleaseInfo, SyllableProgress,
};

use crate::audio_capture::CaptureSource;
use crate::backend::{
    decode_bgra_image, spawn_backend, BackendCommand, BackendEvent, BackendHandle, BackendStatus,
    UpdateState,
};
use crate::gap_indicator::{render_gap_indicator, GapRenderParams, PREVIEW_CYCLE_SEC};
use crate::settings::{
    normalize_hex, AccentPreset, DesktopSettings, LyricsAlignment, RomanizationMode,
};
use crate::settings_view::{sanitize_clipboard_text, SettingsField, SettingsTab};
use crate::win32_window;

const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/branding/luckymatch-icon-1024.png");
const DEFAULT_ACCENT_RGB: (u8, u8, u8) = (56, 189, 248);

const SELECTABLE_PROVIDERS: [LyricsSource; 5] = [
    LyricsSource::SpicyLyrics,
    LyricsSource::Amll,
    LyricsSource::NetEase,
    LyricsSource::LrcLib,
    LyricsSource::Custom,
];

pub struct LuckyMatchView {
    pub(crate) focus_handle: FocusHandle,
    backend: BackendHandle,
    _poll_task: Task<()>,
    app_icon: Option<Arc<RenderImage>>,

    pub(crate) settings: DesktopSettings,
    pub(crate) settings_open: bool,
    pub(crate) active_settings_tab: SettingsTab,
    pub(crate) focused_field: Option<SettingsField>,
    pub(crate) custom_accent_input: String,
    pub(crate) preview_time_sec: f64,
    pub(crate) preview_playing: bool,
    pub(crate) spotify_client_id_input: String,
    pub(crate) spotify_client_secret_input: String,
    pub(crate) spicy_lyrics_api_key_input: String,
    pub(crate) show_spotify_secret: bool,
    pub(crate) show_spicy_key: bool,
    pub(crate) credentials_status: Option<(String, bool)>,
    pending_credentials_save: bool,

    pub(crate) cache_file_count: usize,
    pub(crate) cache_dir: Option<PathBuf>,
    pub(crate) custom_dir: Option<PathBuf>,

    source: CaptureSource,
    auto_sync: bool,
    always_on_top: bool,
    compact_mode: bool,
    overlay_hovered: bool,

    provider_menu_open: bool,
    selected_provider: Option<LyricsSource>,
    fetching_provider: Option<LyricsSource>,
    refreshing_lyrics: bool,
    available_providers: HashMap<LyricsSource, LyricsKind>,
    unavailable_providers: HashSet<LyricsSource>,

    status: BackendStatus,
    track: Option<RecognizedTrack>,
    clock: Option<PlaybackClock>,
    lyrics: Option<LyricsResult>,
    cover_image: Option<Arc<RenderImage>>,
    cover_url: Option<String>,
    accent_rgb: (u8, u8, u8),

    visual_focus: f32,
    gap_open_progress: f32,
    beat_level: f32,
    anim_started_at: Instant,
    pending_seek_candidate: Option<(f64, Instant)>,
    last_frame_at: Instant,
    song_end_triggered: bool,

    pub(crate) update_state: UpdateState,
    update_dismissed: bool,
    pending_quit_for_update: bool,
}

impl LuckyMatchView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = DesktopSettings::load();
        let backend = spawn_backend(
            settings.default_source,
            settings.auto_sync_on_launch,
            settings.preferred_lyrics_provider,
        );

        win32_window::set_window_opacity(window, settings.active_opacity(false));

        // Lightweight poller wakes GPUI when background events arrive or while capturing.
        let poll_task = cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            let keep_going = this
                .update(cx, |view, cx| {
                    let changed = view.drain_backend_events();
                    let triggered = view.check_song_finished();
                    if view.pending_quit_for_update {
                        view.shutdown();
                        cx.quit();
                        return;
                    }
                    let capturing = matches!(view.status, BackendStatus::Capturing { .. });
                    if changed || triggered || capturing {
                        cx.notify();
                    }
                })
                .is_ok();
            if !keep_going {
                break;
            }
        });

        let initial_source = settings.default_source;
        let initial_auto_sync = settings.auto_sync_on_launch;
        let initial_custom_hex = settings.custom_accent_hex.clone();

        Self {
            focus_handle: cx.focus_handle(),
            backend,
            _poll_task: poll_task,
            app_icon: decode_bgra_image(APP_ICON_PNG),
            settings,
            settings_open: false,
            active_settings_tab: SettingsTab::Customization,
            focused_field: None,
            custom_accent_input: initial_custom_hex,
            preview_time_sec: 0.4,
            preview_playing: true,
            spotify_client_id_input: String::new(),
            spotify_client_secret_input: String::new(),
            spicy_lyrics_api_key_input: String::new(),
            show_spotify_secret: false,
            show_spicy_key: false,
            credentials_status: None,
            pending_credentials_save: false,
            cache_file_count: 0,
            cache_dir: None,
            custom_dir: None,
            source: initial_source,
            auto_sync: initial_auto_sync,
            always_on_top: false,
            compact_mode: false,
            overlay_hovered: false,
            provider_menu_open: false,
            selected_provider: None,
            fetching_provider: None,
            refreshing_lyrics: false,
            available_providers: HashMap::new(),
            unavailable_providers: HashSet::new(),
            status: BackendStatus::Idle,
            track: None,
            clock: None,
            lyrics: None,
            cover_image: None,
            cover_url: None,
            accent_rgb: DEFAULT_ACCENT_RGB,
            visual_focus: 0.0,
            gap_open_progress: 0.0,
            beat_level: 0.0,
            anim_started_at: Instant::now(),
            pending_seek_candidate: None,
            last_frame_at: Instant::now(),
            song_end_triggered: false,
            update_state: UpdateState::Idle,
            update_dismissed: false,
            pending_quit_for_update: false,
        }
    }

    pub fn shutdown(&self) {
        let _ = self.backend.cmd_tx.send(BackendCommand::Shutdown);
    }

    fn apply_window_opacity(&self, window: &Window) {
        win32_window::set_window_opacity(window, self.settings.active_opacity(self.compact_mode));
    }

    pub(crate) fn update_settings(
        &mut self,
        window: &mut Window,
        mutate: impl FnOnce(&mut DesktopSettings),
    ) {
        let prev_height = self.settings.overlay_window_height();
        mutate(&mut self.settings);
        self.settings.clamp_in_place();
        let _ = self.settings.save();

        if let Some(clock) = &mut self.clock {
            clock.hold_gap_sec = self.settings.gap_min_sec;
        }
        self.apply_window_opacity(window);

        if self.compact_mode {
            let new_height = self.settings.overlay_window_height();
            if (new_height - prev_height).abs() > 1.0 {
                window.resize(size(px(560.0), px(new_height)));
            }
        }
    }

    pub(crate) fn set_preferred_provider(
        &mut self,
        provider: Option<LyricsSource>,
        window: &mut Window,
    ) {
        self.update_settings(window, |s| {
            s.preferred_lyrics_provider = provider;
        });
        let _ = self
            .backend
            .cmd_tx
            .send(BackendCommand::SetPreferredProvider(provider));
    }

    pub(crate) fn clear_lyrics_cache(&self) {
        let _ = self.backend.cmd_tx.send(BackendCommand::ClearLyricsCache);
    }

    fn open_settings(&mut self) {
        self.settings_open = true;
        self.provider_menu_open = false;
        self.focused_field = None;
        self.credentials_status = None;
    }

    pub(crate) fn close_settings(&mut self) {
        self.settings_open = false;
        self.focused_field = None;
    }

    fn toggle_settings(&mut self) {
        if self.settings_open {
            self.close_settings();
        } else {
            self.open_settings();
        }
    }

    fn field_mut(&mut self, field: SettingsField) -> &mut String {
        match field {
            SettingsField::SpotifyClientId => &mut self.spotify_client_id_input,
            SettingsField::SpotifyClientSecret => &mut self.spotify_client_secret_input,
            SettingsField::SpicyLyricsApiKey => &mut self.spicy_lyrics_api_key_input,
            SettingsField::CustomAccentHex => &mut self.custom_accent_input,
        }
    }

    pub(crate) fn toggle_secret_visibility(&mut self, field: SettingsField) {
        match field {
            SettingsField::SpotifyClientSecret => {
                self.show_spotify_secret = !self.show_spotify_secret;
            }
            SettingsField::SpicyLyricsApiKey => {
                self.show_spicy_key = !self.show_spicy_key;
            }
            SettingsField::SpotifyClientId | SettingsField::CustomAccentHex => {}
        }
    }

    pub(crate) fn clear_field(&mut self, field: SettingsField) {
        self.field_mut(field).clear();
        if field != SettingsField::CustomAccentHex {
            self.credentials_status = None;
        }
    }

    pub(crate) fn paste_into_field(
        &mut self,
        field: SettingsField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let clean = sanitize_clipboard_text(&text);
            if !clean.is_empty() {
                if field == SettingsField::CustomAccentHex {
                    let filtered: String = clean
                        .chars()
                        .filter(|c| *c == '#' || c.is_ascii_hexdigit())
                        .take(7)
                        .collect();
                    if !filtered.is_empty() {
                        self.custom_accent_input = filtered;
                        self.apply_custom_accent_if_valid(window);
                    }
                } else {
                    self.field_mut(field).push_str(&clean);
                    self.credentials_status = None;
                }
            }
        }
    }

    fn apply_custom_accent_if_valid(&mut self, window: &mut Window) {
        if let Some(norm) = normalize_hex(&self.custom_accent_input) {
            self.update_settings(window, |s| {
                s.accent_preset = AccentPreset::Custom;
                s.custom_accent_hex = norm;
            });
        }
    }

    pub(crate) fn save_credentials(&mut self) {
        let trim_opt = |s: &str| {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        };
        let cfg = LuckyMatchConfig {
            spotify_client_id: trim_opt(&self.spotify_client_id_input),
            spotify_client_secret: trim_opt(&self.spotify_client_secret_input),
            spicy_lyrics_api_key: trim_opt(&self.spicy_lyrics_api_key_input),
            cache_dir: self.cache_dir.clone(),
            custom_lyrics_dir: self.custom_dir.clone(),
        };
        self.pending_credentials_save = true;
        self.credentials_status = Some(("Saving…".to_string(), false));
        let _ = self.backend.cmd_tx.send(BackendCommand::ReloadConfig(cfg));
    }

    fn select_lyrics_provider(&mut self, choice: Option<LyricsSource>) {
        self.provider_menu_open = false;
        self.selected_provider = choice;
        match choice {
            None => {
                self.fetching_provider = None;
            }
            Some(src) => {
                self.unavailable_providers.remove(&src);
                if self.available_providers.contains_key(&src) {
                    self.fetching_provider = None;
                } else {
                    self.fetching_provider = Some(src);
                }
            }
        }
        let _ = self
            .backend
            .cmd_tx
            .send(BackendCommand::SelectLyricsProvider(choice));
    }

    fn refresh_lyrics(&mut self) {
        if self.refreshing_lyrics || self.track.is_none() {
            return;
        }
        self.provider_menu_open = false;
        self.refreshing_lyrics = true;
        let _ = self
            .backend
            .cmd_tx
            .send(BackendCommand::RefreshLyrics {
                source: self.selected_provider,
            });
    }

    fn drain_backend_events(&mut self) -> bool {
        let mut any = false;
        while let Ok(ev) = self.backend.event_rx.try_recv() {
            any = true;
            match ev {
                BackendEvent::StatusChanged(status) => {
                    self.status = status;
                }
                BackendEvent::TrackMatched {
                    track,
                    same_song,
                    is_manual,
                    force_resync,
                } => {
                    if same_song {
                        if let Some(existing_clock) = &mut self.clock {
                            let predicted = existing_clock.position_now();
                            let measured = track.clock.position_now();
                            let drift = (measured - predicted).abs();
                            if is_manual || force_resync {
                                existing_clock.resync(
                                    measured,
                                    track.recognition.timeskew,
                                    Instant::now(),
                                );
                                self.pending_seek_candidate = None;
                            } else if drift <= 0.6 {
                                self.pending_seek_candidate = None;
                            } else if drift <= 8.0 {
                                existing_clock.resync(
                                    measured,
                                    track.recognition.timeskew,
                                    Instant::now(),
                                );
                                self.pending_seek_candidate = None;
                            } else {
                                // Large jump (>8s) on auto-sync is often a chorus repeating near the end;
                                // require a second consecutive auto-check within 2.5s before accepting.
                                let confirmed = self
                                    .pending_seek_candidate
                                    .is_some_and(|(prev_pos, at)| {
                                        at.elapsed() < Duration::from_secs(60)
                                            && (prev_pos - measured).abs() <= 2.5
                                    });
                                if confirmed {
                                    existing_clock.resync(
                                        measured,
                                        track.recognition.timeskew,
                                        Instant::now(),
                                    );
                                    self.pending_seek_candidate = None;
                                } else {
                                    self.pending_seek_candidate = Some((measured, Instant::now()));
                                }
                            }
                            existing_clock.hold_gap_sec = self.settings.gap_min_sec;
                        } else {
                            let mut clock = track.clock.clone();
                            clock.hold_gap_sec = self.settings.gap_min_sec;
                            self.clock = Some(clock);
                            self.pending_seek_candidate = None;
                        }
                        self.track = Some(track);
                        self.reset_song_end_if_before_trigger();
                    } else {
                        let mut clock = track.clock.clone();
                        clock.hold_gap_sec = self.settings.gap_min_sec;
                        self.clock = Some(clock);
                        self.track = Some(track);
                        self.lyrics = None;
                        self.cover_image = None;
                        self.cover_url = None;
                        self.visual_focus = 0.0;
                        self.gap_open_progress = 0.0;
                        self.pending_seek_candidate = None;
                        self.song_end_triggered = false;
                        self.provider_menu_open = false;
                        self.selected_provider = None;
                        self.fetching_provider = None;
                        self.refreshing_lyrics = false;
                        self.available_providers.clear();
                        self.unavailable_providers.clear();
                        self.maybe_defer_mid_song_reverify();
                    }
                }
                BackendEvent::LyricsUpdated {
                    result,
                    force_replace,
                } => {
                    if self.fetching_provider == Some(result.source) {
                        self.fetching_provider = None;
                    }
                    self.unavailable_providers.remove(&result.source);
                    let should_replace = force_replace
                        || self
                            .lyrics
                            .as_ref()
                            .is_none_or(|existing| result.quality_score() > existing.quality_score());
                    if should_replace {
                        self.lyrics = Some(result);
                        self.reset_song_end_if_before_trigger();
                    }
                }
                BackendEvent::LyricsProvidersUpdated(list) => {
                    self.available_providers.clear();
                    for (src, kind) in list {
                        self.available_providers.insert(src, kind);
                        self.unavailable_providers.remove(&src);
                    }
                }
                BackendEvent::LyricsProviderUnavailable(src) => {
                    if self.fetching_provider == Some(src) {
                        self.fetching_provider = None;
                    }
                    if self.selected_provider == Some(src) {
                        self.selected_provider = None;
                    }
                    self.unavailable_providers.insert(src);
                }
                BackendEvent::LyricsRefreshing(flag) => {
                    self.refreshing_lyrics = flag;
                }
                BackendEvent::ConfigLoaded(cfg) => {
                    self.spotify_client_id_input =
                        cfg.spotify_client_id.clone().unwrap_or_default();
                    self.spotify_client_secret_input =
                        cfg.spotify_client_secret.clone().unwrap_or_default();
                    self.spicy_lyrics_api_key_input =
                        cfg.spicy_lyrics_api_key.clone().unwrap_or_default();
                    self.cache_dir = cfg.cache_dir.clone();
                    self.custom_dir = cfg.custom_lyrics_dir.clone();
                    if self.pending_credentials_save {
                        self.pending_credentials_save = false;
                        self.credentials_status =
                            Some(("Saved & reloaded".to_string(), false));
                    }
                }
                BackendEvent::ConfigSaveError(err) => {
                    self.pending_credentials_save = false;
                    self.credentials_status = Some((truncate_str(&err, 44), true));
                }
                BackendEvent::CacheStatus {
                    count,
                    cache_dir,
                    custom_dir,
                } => {
                    self.cache_file_count = count;
                    self.cache_dir = cache_dir;
                    self.custom_dir = custom_dir;
                }
                BackendEvent::CoverLoaded {
                    art_url,
                    image,
                    accent_rgb,
                } => {
                    let matches_current = self
                        .track
                        .as_ref()
                        .and_then(|t| t.recognition.album_art.as_deref())
                        == Some(art_url.as_str());
                    if matches_current {
                        self.cover_url = Some(art_url);
                        self.cover_image = Some(image);
                        self.accent_rgb = accent_rgb;
                    }
                }
                BackendEvent::UpdateStateChanged(state) => {
                    if matches!(state, UpdateState::Available(_)) {
                        self.update_dismissed = false;
                    }
                    self.update_state = state;
                }
                BackendEvent::QuitForUpdate => {
                    self.pending_quit_for_update = true;
                }
            }
        }
        any
    }

    pub(crate) fn check_for_updates(&mut self) {
        if matches!(
            self.update_state,
            UpdateState::Checking | UpdateState::Downloading { .. } | UpdateState::Launching { .. }
        ) {
            return;
        }
        if matches!(self.update_state, UpdateState::Available(_)) && self.update_dismissed {
            self.update_dismissed = false;
            return;
        }
        let _ = self
            .backend
            .cmd_tx
            .send(BackendCommand::CheckForUpdates { manual: true });
    }

    pub(crate) fn install_update(&mut self, release: ReleaseInfo) {
        self.update_dismissed = false;
        let _ = self
            .backend
            .cmd_tx
            .send(BackendCommand::InstallUpdate(release));
    }

    fn dismiss_update(&mut self) {
        self.update_dismissed = true;
        if matches!(
            self.update_state,
            UpdateState::Error(_) | UpdateState::UpToDate
        ) {
            self.update_state = UpdateState::Idle;
        }
    }

    fn trigger_identify(&self) {
        let is_busy = matches!(
            self.status,
            BackendStatus::Capturing { .. } | BackendStatus::Identifying
        );
        let cmd = if is_busy {
            BackendCommand::CancelIdentify
        } else {
            BackendCommand::IdentifyNow
        };
        let _ = self.backend.cmd_tx.send(cmd);
    }

    fn toggle_source(&mut self) {
        self.source = self.source.toggled();
        let _ = self
            .backend
            .cmd_tx
            .send(BackendCommand::SetSource(self.source));
    }

    fn known_duration_ms(&self) -> Option<u64> {
        self.track
            .as_ref()
            .and_then(|t| t.spotify.as_ref().map(|s| s.duration_ms))
            .filter(|&d| d > 0)
            .or_else(|| self.lyrics.as_ref().and_then(|l| l.duration_ms).filter(|&d| d > 0))
    }

    fn song_end_trigger_sec(&self) -> Option<f64> {
        self.track.as_ref()?;
        compute_song_end_trigger_sec(
            self.known_duration_ms(),
            self.lyrics.as_ref().map(|l| &l.document),
        )
    }

    fn maybe_defer_mid_song_reverify(&self) {
        if !self.auto_sync {
            return;
        }
        let Some(clock) = &self.clock else {
            return;
        };
        if clock.is_paused() {
            return;
        }
        let Some(trigger_sec) = self.song_end_trigger_sec() else {
            return;
        };
        if trigger_sec - clock.position_now() <= 63.0 {
            let _ = self.backend.cmd_tx.send(BackendCommand::DeferMidSongReverify);
        }
    }

    fn reset_song_end_if_before_trigger(&mut self) {
        if let Some(trigger) = self.song_end_trigger_sec() {
            if self
                .clock
                .as_ref()
                .is_some_and(|c| c.position_now() < trigger - 2.0)
            {
                self.song_end_triggered = false;
            }
        }
        self.maybe_defer_mid_song_reverify();
    }

    fn check_song_finished(&mut self) -> bool {
        if !self.auto_sync || self.song_end_triggered {
            return false;
        }
        let is_busy = matches!(
            self.status,
            BackendStatus::Capturing { .. } | BackendStatus::Identifying
        );
        if is_busy {
            return false;
        }
        let Some(clock) = &self.clock else {
            return false;
        };
        if clock.is_paused() {
            return false;
        }
        let Some(trigger_sec) = self.song_end_trigger_sec() else {
            return false;
        };
        let pos_now = clock.position_now();
        if pos_now < trigger_sec {
            return false;
        }

        self.song_end_triggered = true;
        let duration_sec = self.known_duration_ms().map(|d| d as f64 / 1000.0);
        let _ = self.backend.cmd_tx.send(BackendCommand::IdentifyNextSong {
            prev_pos_sec: pos_now,
            duration_sec,
        });
        true
    }

    fn toggle_auto_sync(&mut self) {
        self.auto_sync = !self.auto_sync;
        if !self.auto_sync {
            self.song_end_triggered = false;
        }
        let _ = self
            .backend
            .cmd_tx
            .send(BackendCommand::SetAutoSync(self.auto_sync));
        if self.auto_sync {
            self.maybe_defer_mid_song_reverify();
            self.check_song_finished();
        }
    }

    fn toggle_pin(&mut self, window: &mut Window) {
        self.always_on_top = !self.always_on_top;
        win32_window::set_always_on_top(window, self.always_on_top);
    }

    fn toggle_compact(&mut self, window: &mut Window) {
        self.compact_mode = !self.compact_mode;
        self.provider_menu_open = false;
        if self.compact_mode {
            let h = self.settings.overlay_window_height();
            window.resize(size(px(560.0), px(h)));
        } else {
            window.resize(size(px(560.0), px(720.0)));
        }
        self.apply_window_opacity(window);
    }

    fn nudge_offset(&mut self, delta: f64) {
        if let Some(clock) = &mut self.clock {
            clock.nudge(delta);
        }
        self.reset_song_end_if_before_trigger();
    }

    fn reset_offset(&mut self) {
        if let Some(clock) = &mut self.clock {
            clock.set_manual_offset(0.0);
        }
        self.reset_song_end_if_before_trigger();
    }

    fn toggle_pause(&mut self) {
        let paused = if let Some(clock) = &mut self.clock {
            if clock.is_paused() {
                clock.resume();
            } else {
                clock.pause();
            }
            Some(clock.is_paused())
        } else {
            None
        };
        if let Some(is_paused) = paused {
            let _ = self
                .backend
                .cmd_tx
                .send(BackendCommand::SetPlaybackPaused(is_paused));
            if !is_paused {
                self.maybe_defer_mid_song_reverify();
            }
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = &event.keystroke.modifiers;

        if key == "escape" {
            if self.focused_field.is_some() {
                self.focused_field = None;
                cx.notify();
                return;
            }
            if self.settings_open {
                self.close_settings();
                cx.notify();
                return;
            }
            if self.provider_menu_open {
                self.provider_menu_open = false;
                cx.notify();
                return;
            }
            return;
        }

        // Handle typing inside a focused Settings text field (suppressing karaoke hotkeys).
        if let Some(field) = self.focused_field {
            if key == "backspace" {
                if mods.control || mods.platform {
                    self.field_mut(field).clear();
                } else {
                    self.field_mut(field).pop();
                }
                if field == SettingsField::CustomAccentHex {
                    self.apply_custom_accent_if_valid(window);
                } else {
                    self.credentials_status = None;
                }
                cx.notify();
                return;
            }
            if key == "tab" {
                self.focused_field = Some(if mods.shift {
                    field.prev()
                } else {
                    field.next()
                });
                cx.notify();
                return;
            }
            if key == "enter" {
                if field == SettingsField::CustomAccentHex {
                    self.apply_custom_accent_if_valid(window);
                    self.focused_field = None;
                } else {
                    self.save_credentials();
                }
                cx.notify();
                return;
            }
            if (mods.control || mods.platform) && key.eq_ignore_ascii_case("v") {
                self.paste_into_field(field, window, cx);
                cx.notify();
                return;
            }
            if (mods.control || mods.platform) && key.eq_ignore_ascii_case("u") {
                self.clear_field(field);
                cx.notify();
                return;
            }
            if !mods.control && !mods.alt && !mods.platform {
                let raw_ch = if let Some(ch) = &event.keystroke.key_char {
                    sanitize_clipboard_text(ch)
                } else if key.chars().count() == 1 {
                    if mods.shift {
                        key.to_uppercase()
                    } else {
                        key.to_string()
                    }
                } else {
                    String::new()
                };
                if !raw_ch.is_empty() {
                    if field == SettingsField::CustomAccentHex {
                        for c in raw_ch.chars() {
                            if (c == '#' || c.is_ascii_hexdigit())
                                && self.custom_accent_input.chars().count() < 7
                            {
                                self.custom_accent_input.push(c);
                            }
                        }
                        self.apply_custom_accent_if_valid(window);
                    } else {
                        self.field_mut(field).push_str(&raw_ch);
                        self.credentials_status = None;
                    }
                    cx.notify();
                    return;
                }
            }
            return;
        }

        // Suppress karaoke hotkeys while Settings modal is open.
        if self.settings_open {
            if key == "," {
                self.close_settings();
                cx.notify();
            }
            return;
        }

        match key {
            "," => self.open_settings(),
            "r" => self.trigger_identify(),
            "[" => self.nudge_offset(-0.2),
            "]" => self.nudge_offset(0.2),
            "0" => self.reset_offset(),
            "space" => self.toggle_pause(),
            "t" => self.toggle_pin(window),
            "o" => self.toggle_compact(window),
            "m" => self.toggle_source(),
            "a" => self.toggle_auto_sync(),
            _ => return,
        }
        cx.notify();
    }

    fn effective_accent_rgb(&self) -> (u8, u8, u8) {
        self.settings
            .resolve_accent_rgb(self.accent_rgb, DEFAULT_ACCENT_RGB)
    }

    pub(crate) fn accent_color(&self, alpha: f32) -> Rgba {
        let (r, g, b) = self.effective_accent_rgb();
        Rgba {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: alpha,
        }
    }

    fn backdrop_top(&self) -> Rgba {
        let (r, g, b) = self.effective_accent_rgb();
        let mix = 0.22f32;
        let base_r = 0x0d as f32 / 255.0;
        let base_g = 0x0f as f32 / 255.0;
        let base_b = 0x15 as f32 / 255.0;
        Rgba {
            r: base_r * (1.0 - mix) + (r as f32 / 255.0) * mix,
            g: base_g * (1.0 - mix) + (g as f32 / 255.0) * mix,
            b: base_b * (1.0 - mix) + (b as f32 / 255.0) * mix,
            a: 1.0,
        }
    }

    fn render_titlebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (status_label, status_color) = self.status_badge();
        let accent_bg = self.accent_color(0.28);
        let accent_border = self.accent_color(0.75);
        let show_status_badge = !(self.compact_mode && self.settings.hide_overlay_badges);

        div()
            .h(px(38.0))
            .w_full()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(rgba(0xffffff10))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        win32_window::start_window_drag(window);
                        cx.stop_propagation();
                    })
                    .when_some(self.app_icon.clone(), |d, icon| {
                        d.child(
                            img(icon)
                                .size(px(18.0))
                                .rounded(px(4.0))
                                .object_fit(ObjectFit::Cover),
                        )
                    })
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xffffff))
                            .child("LuckyMatch"),
                    )
                    .when(show_status_badge, |d| {
                        d.child(
                            div()
                                .px_2()
                                .py(px(2.0))
                                .rounded_full()
                                .bg(rgba(0xffffff10))
                                .text_xs()
                                .text_color(status_color)
                                .child(status_label),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(!self.compact_mode, |d| {
                        let (label, highlight) = match &self.update_state {
                            UpdateState::Checking => ("Checking…".to_string(), false),
                            UpdateState::UpToDate => ("Up to date".to_string(), false),
                            UpdateState::Available(_) => ("Update".to_string(), true),
                            UpdateState::Downloading { .. } => ("Updating…".to_string(), true),
                            UpdateState::Launching { .. } => ("Restarting…".to_string(), true),
                            UpdateState::Idle | UpdateState::Error(_) => {
                                (concat!("v", env!("CARGO_PKG_VERSION")).to_string(), false)
                            }
                        };
                        d.child(pill_button(
                            "btn-update-check",
                            label,
                            highlight,
                            accent_bg,
                            accent_border,
                            cx.listener(|this, _, _, cx| {
                                this.check_for_updates();
                                cx.notify();
                            }),
                        ))
                    })
                    .child(pill_button(
                        "toggle-settings",
                        if self.compact_mode {
                            "⚙"
                        } else {
                            "⚙ Settings"
                        },
                        self.settings_open,
                        accent_bg,
                        accent_border,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_settings();
                            cx.notify();
                        }),
                    ))
                    .child(pill_button(
                        "toggle-compact",
                        if self.compact_mode { "Full" } else { "Overlay" },
                        self.compact_mode,
                        accent_bg,
                        accent_border,
                        cx.listener(|this, _, window, cx| {
                            this.toggle_compact(window);
                            cx.notify();
                        }),
                    ))
                    .child(pill_button(
                        "toggle-pin",
                        if self.always_on_top { "Pinned" } else { "Pin" },
                        self.always_on_top,
                        accent_bg,
                        accent_border,
                        cx.listener(|this, _, window, cx| {
                            this.toggle_pin(window);
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .id("win-min")
                            .w(px(26.0))
                            .h(px(24.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_sm()
                            .text_color(rgba(0xffffff99))
                            .hover(|s| s.bg(rgba(0xffffff18)).text_color(rgb(0xffffff)))
                            .on_click(|_, window, _| window.minimize_window())
                            .child("–"),
                    )
                    .child(
                        div()
                            .id("win-close")
                            .w(px(26.0))
                            .h(px(24.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_sm()
                            .text_color(rgba(0xffffff99))
                            .hover(|s| s.bg(rgba(0xef4444cc)).text_color(rgb(0xffffff)))
                            .on_click(|_, window, _| window.remove_window())
                            .child("×"),
                    ),
            )
    }

    fn render_update_banner(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let accent_bg = self.accent_color(0.24);
        let accent_border = self.accent_color(0.75);

        match &self.update_state {
            UpdateState::Available(info) if !self.update_dismissed => {
                let release = info.clone();
                let ver = info.version.clone();
                div()
                    .w_full()
                    .px_4()
                    .py_2()
                    .bg(self.accent_color(0.14))
                    .border_b_1()
                    .border_color(self.accent_color(0.35))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(0xf8fafc))
                            .truncate()
                            .child(format!("Update available: v{ver}")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("btn-install-update")
                                    .px_2p5()
                                    .py(px(3.0))
                                    .rounded_md()
                                    .bg(self.accent_color(0.88))
                                    .hover(|s| s.opacity(0.9))
                                    .cursor_pointer()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0x070a10))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.install_update(release.clone());
                                        cx.notify();
                                    }))
                                    .child("Update now"),
                            )
                            .child(
                                div()
                                    .id("btn-dismiss-update")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(rgba(0xffffff99))
                                    .hover(|s| s.bg(rgba(0xffffff18)).text_color(rgb(0xffffff)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dismiss_update();
                                        cx.notify();
                                    }))
                                    .child("×"),
                            ),
                    )
                    .into_any_element()
            }
            UpdateState::Downloading { version, progress } => {
                let pct = progress.map(|p| (p.clamp(0.0, 1.0) * 100.0).round() as u32);
                let text = match pct {
                    Some(p) => format!("Downloading v{version}… {p}%"),
                    None => format!("Downloading v{version}…"),
                };
                let bar_frac = progress.unwrap_or(0.35).clamp(0.0, 1.0);
                div()
                    .w_full()
                    .px_4()
                    .py_2()
                    .bg(self.accent_color(0.12))
                    .border_b_1()
                    .border_color(self.accent_color(0.30))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(0xf8fafc))
                            .child(text),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(3.0))
                            .rounded_full()
                            .bg(rgba(0xffffff1a))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(bar_frac))
                                    .bg(self.accent_color(0.95)),
                            ),
                    )
                    .into_any_element()
            }
            UpdateState::Launching { version } => div()
                .w_full()
                .px_4()
                .py_2()
                .bg(self.accent_color(0.16))
                .border_b_1()
                .border_color(self.accent_color(0.35))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(0xf8fafc))
                .child(format!(
                    "Installing v{version}… LuckyMatch will restart shortly"
                ))
                .into_any_element(),
            UpdateState::Error(msg) => div()
                .w_full()
                .px_4()
                .py_2()
                .bg(rgba(0xef444422))
                .border_b_1()
                .border_color(rgba(0xef444455))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(0xfca5a5))
                        .truncate()
                        .child(format!("Update failed: {}", truncate_str(msg, 46))),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(pill_button(
                            "btn-retry-update",
                            "Retry",
                            false,
                            accent_bg,
                            accent_border,
                            cx.listener(|this, _, _, cx| {
                                this.check_for_updates();
                                cx.notify();
                            }),
                        ))
                        .child(
                            div()
                                .id("btn-dismiss-update-err")
                                .px_2()
                                .py(px(3.0))
                                .rounded_sm()
                                .cursor_pointer()
                                .text_xs()
                                .text_color(rgba(0xffffff99))
                                .hover(|s| s.bg(rgba(0xffffff18)).text_color(rgb(0xffffff)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dismiss_update();
                                    cx.notify();
                                }))
                                .child("×"),
                        ),
                )
                .into_any_element(),
            _ => div().into_any_element(),
        }
    }

    fn status_badge(&self) -> (SharedString, Rgba) {
        match &self.status {
            BackendStatus::Capturing {
                source,
                started_at,
                duration_sec,
            } => {
                let raw = started_at.elapsed().as_secs_f32();
                let elapsed = match duration_sec {
                    Some(d) => raw.min(*d),
                    None => raw,
                };
                (
                    format!("Listening ({}) {:.1}s", source.label(), elapsed).into(),
                    rgb(0x38bdf8),
                )
            }
            BackendStatus::Identifying => ("Identifying...".into(), rgb(0xfacc15)),
            BackendStatus::SilentAudio => ("Silence detected".into(), rgba(0xffffff88)),
            BackendStatus::NoMatch => ("No match yet".into(), rgba(0xfbbf24cc)),
            BackendStatus::Error(err) => (
                format!("Error: {}", truncate_str(err, 28)).into(),
                rgb(0xf87171),
            ),
            BackendStatus::Idle => match &self.clock {
                Some(c) if c.is_paused() => ("PAUSED".into(), rgb(0xfbbf24)),
                Some(_) => ("LIVE".into(), rgb(0x4ade80)),
                None => ("Ready".into(), rgba(0xffffff88)),
            },
        }
    }

    fn source_pill_label(&self) -> SharedString {
        if self.refreshing_lyrics {
            return "Refreshing lyrics… ▾".into();
        }
        if let Some(fetching) = self.fetching_provider {
            return format!("Fetching {}… ▾", source_label(fetching)).into();
        }
        match &self.lyrics {
            Some(l) => format!("{} • {:?} ▾", source_label(l.source), l.document.kind).into(),
            None => "Searching lyrics… ▾".into(),
        }
    }

    fn render_header(&self, pos_sec: f64, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(track) = &self.track else {
            return div().into_any_element();
        };

        let title = track.recognition.title.clone();
        let artist = track.recognition.artist.clone();
        let album = track.recognition.album.clone();
        let source_pill = self.source_pill_label();
        let is_cached_badge = self
            .lyrics
            .as_ref()
            .is_some_and(|l| l.from_cache && l.source != LyricsSource::Cache);
        let refresh_compact_label: SharedString = if self.refreshing_lyrics { "…" } else { "↻" }.into();
        let refresh_full_label: SharedString = if self.refreshing_lyrics {
            "Refreshing…"
        } else {
            "↻ Refresh"
        }
        .into();

        if self.compact_mode {
            let show_badges = !self.settings.hide_overlay_badges;
            return div()
                .w_full()
                .px_4()
                .pt_2()
                .pb_1()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .flex_1()
                        .child(self.render_cover_thumb(28.0))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(0xffffff))
                                .truncate()
                                .child(format!("{title} — {artist}")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when(show_badges, |d| {
                            d.child(
                                div()
                                    .id("overlay-source-pill")
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded_full()
                                    .bg(self.accent_color(0.22))
                                    .border_1()
                                    .border_color(if self.provider_menu_open {
                                        self.accent_color(0.8)
                                    } else {
                                        self.accent_color(0.35)
                                    })
                                    .hover(|s| s.bg(self.accent_color(0.35)))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(rgb(0xe2e8f0))
                                    .whitespace_nowrap()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.provider_menu_open = !this.provider_menu_open;
                                        cx.notify();
                                    }))
                                    .child(source_pill),
                            )
                            .when(is_cached_badge, |d| {
                                d.child(
                                    div()
                                        .px_1p5()
                                        .py(px(2.0))
                                        .rounded_full()
                                        .bg(rgba(0xffffff12))
                                        .border_1()
                                        .border_color(rgba(0xffffff20))
                                        .text_xs()
                                        .text_color(rgba(0xffffff99))
                                        .whitespace_nowrap()
                                        .child("Cached"),
                                )
                            })
                            .child(
                                div()
                                    .id("overlay-refresh-lyrics")
                                    .px_1p5()
                                    .py(px(2.0))
                                    .rounded_full()
                                    .bg(rgba(0xffffff14))
                                    .border_1()
                                    .border_color(rgba(0xffffff24))
                                    .when(!self.refreshing_lyrics, |d| {
                                        d.hover(|s| s.bg(rgba(0xffffff28))).cursor_pointer()
                                    })
                                    .text_xs()
                                    .text_color(rgba(0xffffffcc))
                                    .whitespace_nowrap()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_lyrics();
                                        cx.notify();
                                    }))
                                    .child(refresh_compact_label),
                            )
                        })
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgba(0xffffff88))
                                .whitespace_nowrap()
                                .child(format_clock(pos_sec)),
                        ),
                )
                .into_any_element();
        }

        div()
            .w_full()
            .px_5()
            .pt_4()
            .pb_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .border_b_1()
            .border_color(rgba(0xffffff0e))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .min_w_0()
                    .flex_1()
                    .child(self.render_cover_thumb(58.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xffffff))
                                    .truncate()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgba(0xffffffaa))
                                    .truncate()
                                    .child(match album {
                                        Some(alb) => format!("{artist} • {alb}"),
                                        None => artist,
                                    }),
                            )
                            .child(
                                div()
                                    .mt_1()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("lyrics-source-pill")
                                            .px_2p5()
                                            .py(px(2.5))
                                            .rounded_full()
                                            .bg(self.accent_color(if self.provider_menu_open {
                                                0.36
                                            } else {
                                                0.22
                                            }))
                                            .border_1()
                                            .border_color(if self.provider_menu_open {
                                                self.accent_color(0.85)
                                            } else {
                                                self.accent_color(0.35)
                                            })
                                            .hover(|s| s.bg(self.accent_color(0.34)))
                                            .cursor_pointer()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(0xe2e8f0))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.provider_menu_open = !this.provider_menu_open;
                                                cx.notify();
                                            }))
                                            .child(source_pill),
                                    )
                                    .when(is_cached_badge, |d| {
                                        d.child(
                                            div()
                                                .px_2()
                                                .py(px(2.5))
                                                .rounded_full()
                                                .bg(rgba(0xffffff12))
                                                .border_1()
                                                .border_color(rgba(0xffffff20))
                                                .text_xs()
                                                .text_color(rgba(0xffffff99))
                                                .child("Cached"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("lyrics-refresh-btn")
                                            .px_2()
                                            .py(px(2.5))
                                            .rounded_full()
                                            .bg(rgba(0xffffff12))
                                            .border_1()
                                            .border_color(rgba(0xffffff22))
                                            .when(!self.refreshing_lyrics, |d| {
                                                d.hover(|s| s.bg(rgba(0xffffff24))).cursor_pointer()
                                            })
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if self.refreshing_lyrics {
                                                rgba(0xffffff77)
                                            } else {
                                                rgba(0xffffffcc)
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.refresh_lyrics();
                                                cx.notify();
                                            }))
                                            .child(refresh_full_label),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgba(0xffffffcc))
                            .child(format_clock(pos_sec)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgba(0xffffff55))
                            .child(format!("offset {:+.1}s", track.recognition.offset_sec)),
                    ),
            )
            .into_any_element()
    }

    fn render_provider_dropdown(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_source = self.lyrics.as_ref().map(|l| l.source);
        let accent_bg = self.accent_color(0.24);
        let accent_border = self.accent_color(0.75);
        let top_offset = if self.compact_mode { 76.0 } else { 132.0 };

        let mut menu = div()
            .id("provider-dropdown-card")
            .w(px(250.0))
            .p_1p5()
            .rounded_lg()
            .bg(rgba(0x0d111af7))
            .border_1()
            .border_color(rgba(0xffffff24))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_1()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            });

        // Auto (Best) row
        let auto_selected = self.selected_provider.is_none();
        let auto_badge: SharedString = match self.lyrics.as_ref() {
            Some(l) if auto_selected => format!("{:?}", l.document.kind).into(),
            _ => "Best".into(),
        };
        menu = menu.child(
            div()
                .id("provider-opt-auto")
                .w_full()
                .px_2p5()
                .py(px(6.0))
                .rounded_md()
                .border_1()
                .border_color(if auto_selected {
                    accent_border
                } else {
                    rgba(0x00000000)
                })
                .bg(if auto_selected {
                    accent_bg
                } else {
                    rgba(0x00000000)
                })
                .hover(|s| s.bg(rgba(0xffffff16)))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_between()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.select_lyrics_provider(None);
                    cx.notify();
                }))
                .child(
                    div()
                        .text_xs()
                        .font_weight(if auto_selected {
                            FontWeight::BOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(rgb(0xffffff))
                        .child("Auto (Best)"),
                )
                .child(
                    div()
                        .px_1p5()
                        .py(px(1.5))
                        .rounded_full()
                        .bg(rgba(0xffffff14))
                        .text_xs()
                        .text_color(rgba(0xffffffbb))
                        .child(auto_badge),
                ),
        );

        // Specific provider rows
        for src in SELECTABLE_PROVIDERS {
            let is_pinned = self.selected_provider == Some(src);
            let is_active = is_pinned || (self.selected_provider.is_none() && active_source == Some(src));
            let is_fetching = self.fetching_provider == Some(src);
            let detected_kind = self.available_providers.get(&src).copied();
            let is_unavailable = self.unavailable_providers.contains(&src);

            let (badge_text, badge_color) = if is_fetching {
                ("Fetching…", rgb(0xfacc15))
            } else if let Some(kind) = detected_kind {
                match kind {
                    LyricsKind::Syllable => ("Syllable", rgb(0x4ade80)),
                    LyricsKind::Line => ("Line", rgb(0x38bdf8)),
                    LyricsKind::Static => ("Static", rgba(0xffffff88)),
                }
            } else if is_unavailable {
                ("Not found", rgb(0xf87171))
            } else {
                ("Fetch", rgba(0xffffff77))
            };

            let row_id: &'static str = match src {
                LyricsSource::SpicyLyrics => "provider-opt-spicy",
                LyricsSource::Amll => "provider-opt-amll",
                LyricsSource::NetEase => "provider-opt-netease",
                LyricsSource::LrcLib => "provider-opt-lrclib",
                LyricsSource::Custom => "provider-opt-custom",
                LyricsSource::Cache => "provider-opt-cache",
            };

            menu = menu.child(
                div()
                    .id(row_id)
                    .w_full()
                    .px_2p5()
                    .py(px(6.0))
                    .rounded_md()
                    .border_1()
                    .border_color(if is_pinned {
                        accent_border
                    } else {
                        rgba(0x00000000)
                    })
                    .bg(if is_pinned {
                        accent_bg
                    } else if is_active {
                        rgba(0xffffff0c)
                    } else {
                        rgba(0x00000000)
                    })
                    .hover(|s| s.bg(rgba(0xffffff16)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_lyrics_provider(Some(src));
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(if is_active {
                                        FontWeight::BOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .text_color(if is_active {
                                        rgb(0xffffff)
                                    } else {
                                        rgba(0xffffffcc)
                                    })
                                    .child(source_label(src)),
                            )
                            .when(is_active, |d| {
                                d.child(
                                    div()
                                        .size(px(5.0))
                                        .rounded_full()
                                        .bg(self.accent_color(0.95)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py(px(1.5))
                            .rounded_full()
                            .bg(rgba(0xffffff10))
                            .text_xs()
                            .text_color(badge_color)
                            .child(badge_text),
                    ),
            );
        }

        menu = menu
            .child(div().h(px(1.0)).w_full().my_0p5().bg(rgba(0xffffff14)))
            .child(
                div()
                    .id("provider-opt-refresh")
                    .w_full()
                    .px_2p5()
                    .py(px(6.0))
                    .rounded_md()
                    .when(!self.refreshing_lyrics, |d| {
                        d.hover(|s| s.bg(rgba(0xffffff16))).cursor_pointer()
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.refresh_lyrics();
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if self.refreshing_lyrics {
                                rgba(0xffffff77)
                            } else {
                                rgb(0xffffff)
                            })
                            .child(if self.refreshing_lyrics {
                                "Refreshing lyrics…"
                            } else {
                                "↻ Refresh lyrics"
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgba(0xffffff77))
                            .child("Live"),
                    ),
            );

        div()
            .id("provider-dropdown-overlay")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.provider_menu_open = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .absolute()
                    .top(px(top_offset))
                    .when(self.compact_mode, |d| d.right(px(16.0)))
                    .when(!self.compact_mode, |d| d.left(px(82.0)))
                    .child(menu),
            )
    }

    fn render_cover_thumb(&self, size_px: f32) -> impl IntoElement {
        if let Some(cover) = &self.cover_image {
            return img(cover.clone())
                .size(px(size_px))
                .flex_none()
                .rounded_md()
                .object_fit(ObjectFit::Cover)
                .into_any_element();
        }

        div()
            .size(px(size_px))
            .flex_none()
            .rounded_md()
            .bg(self.accent_color(0.25))
            .border_1()
            .border_color(rgba(0xffffff1a))
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgba(0xffffffaa))
            .child("♪")
            .into_any_element()
    }

    fn render_lyrics_stage(&self, pos_sec: f64, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(track) = &self.track else {
            return self.render_welcome_state(cx).into_any_element();
        };
        let _ = track;

        let Some(res) = &self.lyrics else {
            return div()
                .flex_1()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba(0xffffffcc))
                        .child("Fetching synchronized lyrics..."),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgba(0xffffff66))
                        .child("Checking Cache → Spicy Lyrics → AMLL → NetEase → LRCLIB"),
                )
                .into_any_element();
        };

        let snap = evaluate_lyrics_with_config(&res.document, pos_sec, self.settings.gap_config());
        let target_focus = snap.focus_index.unwrap_or(0);

        let (prev_count, next_count) = if self.compact_mode {
            (
                self.settings.overlay_prev_lines,
                self.settings.overlay_next_lines,
            )
        } else {
            (2, 3)
        };
        let start = target_focus.saturating_sub(prev_count);
        let end = (target_focus + next_count + 1).min(res.document.lines.len());

        let scale = self.settings.font_scale;
        let center_lyrics = self.settings.lyrics_alignment == LyricsAlignment::Center;

        // Subtle animated vertical slide offset around the focus index.
        let focus_delta = (target_focus as f32 - self.visual_focus).clamp(-1.5, 1.5);
        let slide_offset = px(focus_delta * 18.0);

        let mut list = div()
            .flex_1()
            .w_full()
            .min_w_0()
            .px_6()
            .py_3()
            .overflow_hidden()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px((if self.compact_mode { 10.0 } else { 16.0 }) * scale.min(1.15)))
            .mt(slide_offset);

        for idx in start..end {
            if self.settings.gap_indicator_enabled {
                if let Some(gap) = snap.gap {
                    if gap.next_line_index == idx && self.gap_open_progress > 0.01 {
                        let sz = self.settings.gap_size.scale()
                            * if self.compact_mode { 0.85 } else { 1.0 };
                        list = list.child(render_gap_indicator(GapRenderParams {
                            progress: gap.progress,
                            remaining_sec: gap.remaining_sec,
                            pos_sec,
                            open_factor: self.gap_open_progress,
                            style: self.settings.gap_style,
                            direction: self.settings.gap_direction,
                            show_countdown: self.settings.gap_show_countdown,
                            show_cue: self.settings.gap_show_cue,
                            warning_pulse: self.settings.gap_warning_pulse,
                            size_scale: sz,
                            alignment: self.settings.gap_alignment,
                            accent: self.accent_color(1.0),
                            reduce_motion: self.settings.reduce_motion,
                        }));
                    }
                }
            }

            let line = &res.document.lines[idx];
            let is_active = snap.active_index == Some(idx)
                && !snap.in_instrumental_gap
                && !snap.after_last_line;
            let dist = idx.abs_diff(target_focus);
            let line_align = if center_lyrics {
                TextAlignMode::Center
            } else if line.opposite_aligned && !self.compact_mode {
                TextAlignMode::Right
            } else {
                TextAlignMode::Left
            };

            let roman_mode = self.settings.romanization_mode;
            let line_tr = line
                .transliterated_text
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());

            if is_active {
                let mut active_box = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .when(line_align == TextAlignMode::Center, |d| d.items_center())
                    .when(line_align == TextAlignMode::Right, |d| d.items_end());

                let lead_px = (if self.compact_mode { 22.0 } else { 27.0 }) * scale;
                let lead_rom = if roman_mode == RomanizationMode::Off {
                    None
                } else {
                    romanized_syllables_for_display(&snap.lead_syllables, line_tr)
                };

                match roman_mode {
                    RomanizationMode::Off => {
                        active_box = active_box.child(render_syllable_line(
                            &snap.lead_syllables,
                            lead_px,
                            FontWeight::BOLD,
                            rgb(0xffffff),
                            rgba(0xffffff4d),
                            line_align,
                            true,
                        ));
                    }
                    RomanizationMode::Subtitles => {
                        active_box = active_box.child(render_syllable_line(
                            &snap.lead_syllables,
                            lead_px,
                            FontWeight::BOLD,
                            rgb(0xffffff),
                            rgba(0xffffff4d),
                            line_align,
                            true,
                        ));
                        if let Some(rom) = lead_rom {
                            active_box = active_box.child(render_syllable_line(
                                &rom,
                                (lead_px * 0.60).max(12.0),
                                FontWeight::MEDIUM,
                                rgba(0xffffffdd),
                                rgba(0xffffff59),
                                line_align,
                                false,
                            ));
                        }
                    }
                    RomanizationMode::Replace => {
                        let display_syls = lead_rom.as_deref().unwrap_or(&snap.lead_syllables);
                        active_box = active_box.child(render_syllable_line(
                            display_syls,
                            lead_px,
                            FontWeight::BOLD,
                            rgb(0xffffff),
                            rgba(0xffffff4d),
                            line_align,
                            true,
                        ));
                    }
                }

                if self.settings.show_background_vocals {
                    let bg_px = (if self.compact_mode { 15.0 } else { 17.0 }) * scale;
                    for bg in &snap.background_lines {
                        let bg_rom = if roman_mode == RomanizationMode::Off {
                            None
                        } else {
                            romanized_syllables_for_display(bg, None)
                        };
                        match roman_mode {
                            RomanizationMode::Off => {
                                active_box = active_box.child(render_syllable_line(
                                    bg,
                                    bg_px,
                                    FontWeight::SEMIBOLD,
                                    rgb(0x9be7ff),
                                    rgba(0x9be7ff44),
                                    line_align,
                                    false,
                                ));
                            }
                            RomanizationMode::Subtitles => {
                                active_box = active_box.child(render_syllable_line(
                                    bg,
                                    bg_px,
                                    FontWeight::SEMIBOLD,
                                    rgb(0x9be7ff),
                                    rgba(0x9be7ff44),
                                    line_align,
                                    false,
                                ));
                                if !self.compact_mode {
                                    if let Some(rom) = bg_rom {
                                        active_box = active_box.child(render_syllable_line(
                                            &rom,
                                            (bg_px * 0.72).max(11.0),
                                            FontWeight::MEDIUM,
                                            rgba(0x9be7ffcc),
                                            rgba(0x9be7ff44),
                                            line_align,
                                            false,
                                        ));
                                    }
                                }
                            }
                            RomanizationMode::Replace => {
                                let display_bg = bg_rom.as_deref().unwrap_or(bg);
                                active_box = active_box.child(render_syllable_line(
                                    display_bg,
                                    bg_px,
                                    FontWeight::SEMIBOLD,
                                    rgb(0x9be7ff),
                                    rgba(0x9be7ff44),
                                    line_align,
                                    false,
                                ));
                            }
                        }
                    }
                }

                list = list.child(active_box);
            } else {
                let (base_font_px, opacity) = match dist {
                    0 => (if self.compact_mode { 20.0 } else { 23.0 }, 0.72),
                    1 => (if self.compact_mode { 15.0 } else { 19.0 }, 0.44),
                    2 => (16.5, 0.24),
                    _ => (15.0, 0.13),
                };
                let font_px = base_font_px * scale;
                let past = snap.active_index.is_some_and(|a| idx < a);
                let final_alpha = if past { opacity * 0.72 } else { opacity };

                let primary_text = match roman_mode {
                    RomanizationMode::Replace => {
                        line_tr.unwrap_or(&line.text).to_string()
                    }
                    RomanizationMode::Off | RomanizationMode::Subtitles => line.text.clone(),
                };

                let mut line_el = div()
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .when(line_align == TextAlignMode::Center, |d| d.text_center())
                    .when(line_align == TextAlignMode::Right, |d| d.text_right())
                    .text_size(px(font_px))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(Rgba {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: final_alpha,
                    })
                    .child(primary_text);

                if roman_mode == RomanizationMode::Subtitles {
                    if let Some(tr) = line_tr {
                        line_el = div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(line_el)
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .when(line_align == TextAlignMode::Center, |d| d.text_center())
                                    .when(line_align == TextAlignMode::Right, |d| d.text_right())
                                    .text_size(px((font_px * 0.66).max(11.0)))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(Rgba {
                                        r: 1.0,
                                        g: 1.0,
                                        b: 1.0,
                                        a: (final_alpha * 0.78).min(0.65),
                                    })
                                    .child(tr.to_string()),
                            );
                    }
                }

                list = list.child(line_el);
            }
        }

        list.into_any_element()
    }

    fn render_welcome_state(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_capturing = matches!(self.status, BackendStatus::Capturing { .. });
        let is_identifying = matches!(self.status, BackendStatus::Identifying);
        let is_busy = is_capturing || is_identifying;

        let pulse = if is_capturing {
            self.beat_level
        } else if is_identifying {
            (self.anim_started_at.elapsed().as_secs_f32() * 5.0).sin() * 0.5 + 0.5
        } else {
            0.0
        };

        let core_size = 76.0 + pulse * 14.0;
        let inner_ring = 96.0 + pulse * 26.0;
        let outer_ring = 114.0 + pulse * 44.0;

        div()
            .flex_1()
            .w_full()
            .px_6()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .id("welcome-music-orb")
                    .size(px(164.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .relative()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.trigger_identify();
                        cx.notify();
                    }))
                    .when(is_busy, |d| {
                        d.child(
                            div()
                                .size(px(outer_ring))
                                .rounded_full()
                                .bg(self.accent_color(0.08 + pulse * 0.14))
                                .border_1()
                                .border_color(self.accent_color(0.15 + pulse * 0.35)),
                        )
                        .child(
                            div()
                                .absolute()
                                .size(px(inner_ring))
                                .rounded_full()
                                .bg(self.accent_color(0.14 + pulse * 0.22)),
                        )
                    })
                    .child(
                        div()
                            .absolute()
                            .size(px(core_size))
                            .rounded_full()
                            .bg(self.accent_color(if is_busy {
                                0.32 + pulse * 0.45
                            } else {
                                0.22
                            }))
                            .border_1()
                            .border_color(self.accent_color(if is_busy {
                                0.70 + pulse * 0.30
                            } else {
                                0.65
                            }))
                            .hover(|s| s.bg(self.accent_color(0.35)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(28.0 + pulse * 6.0))
                            .text_color(rgb(0xffffff))
                            .child("♪"),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .text_center()
                    .whitespace_normal()
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xffffff))
                    .child(if is_capturing {
                        "Listening to the beat..."
                    } else if is_identifying {
                        "Matching song..."
                    } else {
                        "Tap ♪ to identify & sync lyrics"
                    }),
            )
            .child(
                div()
                    .w_full()
                    .text_center()
                    .whitespace_normal()
                    .text_sm()
                    .text_color(rgba(0xffffff88))
                    .child(if is_busy {
                        "Tap ♪ to cancel".to_string()
                    } else {
                        format!(
                            "Source: {} • Auto-Sync {}",
                            self.source.label(),
                            if self.auto_sync { "ON" } else { "OFF" }
                        )
                    }),
            )
    }

    fn render_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let manual_offset = self
            .clock
            .as_ref()
            .map_or(0.0, |c| c.manual_offset_sec());
        let is_paused = self.clock.as_ref().is_some_and(|c| c.is_paused());
        let is_busy = matches!(
            self.status,
            BackendStatus::Capturing { .. } | BackendStatus::Identifying
        );

        let accent_bg = self.accent_color(0.26);
        let accent_border = self.accent_color(0.75);

        div()
            .w_full()
            .px_4()
            .py(px(if self.compact_mode { 8.0 } else { 12.0 }))
            .border_t_1()
            .border_color(rgba(0xffffff12))
            .bg(rgba(0x05070b99))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("btn-resync")
                            .px_3()
                            .py(px(5.0))
                            .rounded_md()
                            .bg(self.accent_color(0.85))
                            .hover(|s| s.opacity(0.9))
                            .cursor_pointer()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0x070a10))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.trigger_identify();
                                cx.notify();
                            }))
                            .child(if is_busy { "Cancel" } else { "Re-sync (R)" }),
                    )
                    .child(pill_button(
                        "btn-source",
                        self.source.label(),
                        false,
                        accent_bg,
                        accent_border,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_source();
                            cx.notify();
                        }),
                    ))
                    .child(pill_button(
                        "btn-autosync",
                        if self.auto_sync { "Auto ON" } else { "Auto OFF" },
                        self.auto_sync,
                        accent_bg,
                        accent_border,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_auto_sync();
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(pill_button(
                        "btn-nudge-minus",
                        "-0.2s",
                        false,
                        accent_bg,
                        accent_border,
                        cx.listener(|this, _, _, cx| {
                            this.nudge_offset(-0.2);
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .id("btn-offset-reset")
                            .px_2()
                            .py(px(4.0))
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(rgba(0xffffffcc))
                            .hover(|s| s.bg(rgba(0xffffff14)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reset_offset();
                                cx.notify();
                            }))
                            .child(format!("{manual_offset:+.1}s")),
                    )
                    .child(pill_button(
                        "btn-nudge-plus",
                        "+0.2s",
                        false,
                        accent_bg,
                        accent_border,
                        cx.listener(|this, _, _, cx| {
                            this.nudge_offset(0.2);
                            cx.notify();
                        }),
                    ))
                    .when(self.clock.is_some(), |d| {
                        d.child(pill_button(
                            "btn-pause",
                            if is_paused { "Resume" } else { "Pause" },
                            is_paused,
                            accent_bg,
                            accent_border,
                            cx.listener(|this, _, _, cx| {
                                this.toggle_pause();
                                cx.notify();
                            }),
                        ))
                    }),
            )
    }
}

impl Drop for LuckyMatchView {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Focusable for LuckyMatchView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for LuckyMatchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drain_backend_events();

        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame_at)
            .as_secs_f32()
            .min(0.1);
        self.last_frame_at = now;

        let raw_level = f32::from_bits(self.backend.live_level.load(Ordering::Relaxed));
        let level_alpha = 1.0 - (-18.0 * dt).exp();
        self.beat_level += (raw_level - self.beat_level) * level_alpha;

        let pos_sec = self.clock.as_ref().map_or(0.0, |c| c.position_now());

        if let (Some(res), Some(_clock)) = (&self.lyrics, &self.clock) {
            let snap =
                evaluate_lyrics_with_config(&res.document, pos_sec, self.settings.gap_config());
            let target = snap.focus_index.unwrap_or(0) as f32;
            let focus_rate = if self.settings.reduce_motion {
                24.0
            } else {
                10.0
            };
            let alpha = 1.0 - (-focus_rate * dt).exp();
            self.visual_focus += (target - self.visual_focus) * alpha;

            let gap_target = if snap.gap.is_some() && self.settings.gap_indicator_enabled {
                1.0f32
            } else {
                0.0f32
            };
            let gap_rate = if self.settings.reduce_motion {
                26.0
            } else {
                11.0
            };
            let gap_alpha = 1.0 - (-gap_rate * dt).exp();
            self.gap_open_progress += (gap_target - self.gap_open_progress) * gap_alpha;
        } else {
            self.gap_open_progress = 0.0;
        }

        let preview_animating = self.settings_open
            && self.active_settings_tab == SettingsTab::Customization
            && self.preview_playing;
        if preview_animating {
            self.preview_time_sec = (self.preview_time_sec + dt as f64) % PREVIEW_CYCLE_SEC;
        }

        let animate = self.clock.as_ref().is_some_and(|c| !c.is_paused())
            || matches!(
                self.status,
                BackendStatus::Capturing { .. } | BackendStatus::Identifying
            )
            || preview_animating;
        if animate {
            window.request_animation_frame();
        }

        let show_controls = !(self.compact_mode
            && self.settings.auto_hide_overlay_controls
            && !self.overlay_hovered
            && !self.settings_open
            && !self.provider_menu_open);

        let bg_alpha = if win32_window::uses_gpui_background_opacity(window) {
            win32_window::clamp_window_opacity(self.settings.active_opacity(self.compact_mode))
        } else {
            1.0
        };
        let mut top_bg = self.backdrop_top();
        top_bg.a *= bg_alpha;
        let mut bottom_bg = rgb(0x080a0f);
        bottom_bg.a *= bg_alpha;

        div()
            .id("luckymatch-root")
            .relative()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if this.overlay_hovered != *hovered {
                    this.overlay_hovered = *hovered;
                    cx.notify();
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(linear_gradient(
                180.,
                linear_color_stop(top_bg, 0.),
                linear_color_stop(bottom_bg, 1.),
            ))
            .text_color(rgb(0xffffff))
            .child(self.render_titlebar(cx))
            .child(self.render_update_banner(cx))
            .child(self.render_header(pos_sec, cx))
            .child(self.render_lyrics_stage(pos_sec, cx))
            .when(show_controls, |d| d.child(self.render_controls(cx)))
            .when(
                self.provider_menu_open && self.track.is_some() && !self.settings_open,
                |d| d.child(self.render_provider_dropdown(cx)),
            )
            .when(self.settings_open, |d| {
                d.child(self.render_settings_modal(cx))
            })
    }
}

pub(crate) fn pill_button(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    accent_bg: Rgba,
    accent_border: Rgba,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2p5()
        .py(px(4.0))
        .rounded_md()
        .border_1()
        .border_color(if active {
            accent_border
        } else {
            rgba(0xffffff1a)
        })
        .bg(if active {
            accent_bg
        } else {
            rgba(0xffffff0d)
        })
        .hover(|s| s.bg(rgba(0xffffff1f)))
        .cursor_pointer()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(0xf8fafc))
        .on_click(on_click)
        .child(label.into())
}

fn expand_for_wrapping(syllables: &[SyllableProgress]) -> Vec<Vec<SyllableProgress>> {
    let mut flat: Vec<SyllableProgress> = Vec::with_capacity(syllables.len());

    for syl in syllables {
        let words: Vec<&str> = syl.text.split_whitespace().collect();
        if words.len() <= 1 {
            flat.push(syl.clone());
            continue;
        }

        let total_chars: usize = words
            .iter()
            .map(|w| w.chars().count().max(1))
            .sum::<usize>()
            .max(1);
        let overall = syl.progress.clamp(0.0, 1.0);
        let mut offset_chars = 0usize;

        for (idx, word) in words.iter().enumerate() {
            let char_len = word.chars().count().max(1);
            let start_frac = offset_chars as f64 / total_chars as f64;
            let end_frac = (offset_chars + char_len) as f64 / total_chars as f64;
            let span = (end_frac - start_frac).max(1e-6);
            let word_progress = ((overall - start_frac) / span).clamp(0.0, 1.0);
            offset_chars += char_len;

            let is_last = idx + 1 == words.len();
            flat.push(SyllableProgress {
                text: (*word).to_string(),
                transliterated_text: None,
                progress: word_progress,
                is_part_of_word: if is_last { syl.is_part_of_word } else { false },
            });
        }
    }

    // Group consecutive intra-word syllables so a multi-syllable word never splits across a wrap.
    let mut groups: Vec<Vec<SyllableProgress>> = Vec::new();
    let mut current: Vec<SyllableProgress> = Vec::new();
    for syl in flat {
        let ends_word = !syl.is_part_of_word;
        current.push(syl);
        if ends_word {
            groups.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        groups.push(current);
    }

    groups
}

fn romanized_syllables_for_display(
    syllables: &[SyllableProgress],
    line_translit: Option<&str>,
) -> Option<Vec<SyllableProgress>> {
    let has_syl_translit = syllables
        .iter()
        .any(|s| s.transliterated_text.as_deref().is_some_and(|t| !t.trim().is_empty()));

    if has_syl_translit {
        let mut out: Vec<SyllableProgress> = Vec::with_capacity(syllables.len());
        for syl in syllables {
            let raw = syl.transliterated_text.as_deref().unwrap_or(&syl.text);
            let ends_word = raw.ends_with(char::is_whitespace);
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                if ends_word {
                    if let Some(last) = out.last_mut() {
                        last.is_part_of_word = false;
                    }
                }
                continue;
            }
            out.push(SyllableProgress {
                text: trimmed.to_string(),
                transliterated_text: None,
                progress: syl.progress,
                is_part_of_word: if ends_word { false } else { syl.is_part_of_word },
            });
        }
        return (!out.is_empty()).then_some(out);
    }

    let tr = line_translit.map(str::trim).filter(|s| !s.is_empty())?;
    let total_weight: usize = syllables
        .iter()
        .map(|s| s.text.chars().count().max(1))
        .sum::<usize>()
        .max(1);
    let weighted_sum: f64 = syllables
        .iter()
        .map(|s| s.progress.clamp(0.0, 1.0) * (s.text.chars().count().max(1) as f64))
        .sum();
    let progress = if syllables.is_empty() {
        0.0
    } else {
        (weighted_sum / total_weight as f64).clamp(0.0, 1.0)
    };

    Some(vec![SyllableProgress {
        text: tr.to_string(),
        transliterated_text: None,
        progress,
        is_part_of_word: false,
    }])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextAlignMode {
    Left,
    Center,
    Right,
}

fn render_syllable_line(
    syllables: &[SyllableProgress],
    font_px: f32,
    weight: FontWeight,
    lit_color: Rgba,
    unlit_color: Rgba,
    align: TextAlignMode,
    lift_active: bool,
) -> impl IntoElement {
    let word_groups = expand_for_wrapping(syllables);
    let word_gap = (font_px * 0.28).round();

    let mut row = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap_y(px(2.0))
        .when(align == TextAlignMode::Center, |d| d.justify_center())
        .when(align == TextAlignMode::Right, |d| d.justify_end());

    for (g_idx, group) in word_groups.iter().enumerate() {
        let mr_px = if g_idx + 1 < word_groups.len() {
            word_gap
        } else {
            0.0
        };

        let mut word_box = div()
            .flex()
            .flex_none()
            .items_baseline()
            .mr(px(mr_px));

        for syl in group {
            let pct = syl.progress.clamp(0.0, 1.0) as f32;
            let sweeping = lift_active && pct > 0.0 && pct < 1.0;

            let syl_box = div()
                .relative()
                .when(sweeping, |d| d.mt(px(-1.5)))
                .text_size(px(font_px))
                .font_weight(weight)
                .child(
                    div()
                        .whitespace_nowrap()
                        .text_color(unlit_color)
                        .child(syl.text.clone()),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .h_full()
                        .w(relative(pct))
                        .overflow_hidden()
                        .child(
                            div()
                                .whitespace_nowrap()
                                .text_color(lit_color)
                                .child(syl.text.clone()),
                        ),
                );

            word_box = word_box.child(syl_box);
        }

        row = row.child(word_box);
    }

    row
}

fn format_clock(sec: f64) -> String {
    let clamped = sec.max(0.0);
    let mins = (clamped / 60.0).floor() as u64;
    let rem = (clamped % 60.0).floor() as u64;
    format!("{mins:02}:{rem:02}")
}

pub(crate) fn source_label(src: LyricsSource) -> &'static str {
    match src {
        LyricsSource::Custom => "Custom",
        LyricsSource::Cache => "Cache",
        LyricsSource::SpicyLyrics => "Spicy Lyrics",
        LyricsSource::Amll => "AMLL TTML",
        LyricsSource::NetEase => "NetEase",
        LyricsSource::LrcLib => "LRCLIB",
    }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_line_mode_into_wrappable_words_with_proportional_progress() {
        let line = vec![SyllableProgress {
            text: "Deep scars hunger".to_string(),
            transliterated_text: None,
            progress: 0.5,
            is_part_of_word: false,
        }];
        let groups = expand_for_wrapping(&line);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0][0].text, "Deep");
        assert_eq!(groups[1][0].text, "scars");
        assert_eq!(groups[2][0].text, "hunger");
        assert!((groups[0][0].progress - 1.0).abs() < 1e-6);
        assert!(groups[1][0].progress > 0.0 && groups[1][0].progress < 1.0);
        assert!((groups[2][0].progress - 0.0).abs() < 1e-6);
    }

    #[test]
    fn keeps_multi_syllable_words_grouped_together() {
        let syls = vec![
            SyllableProgress {
                text: "Hel".to_string(),
                transliterated_text: None,
                progress: 1.0,
                is_part_of_word: true,
            },
            SyllableProgress {
                text: "lo".to_string(),
                transliterated_text: None,
                progress: 0.4,
                is_part_of_word: false,
            },
            SyllableProgress {
                text: "world".to_string(),
                transliterated_text: None,
                progress: 0.0,
                is_part_of_word: false,
            },
        ];
        let groups = expand_for_wrapping(&syls);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].len(), 2);
        assert_eq!(groups[0][0].text, "Hel");
        assert_eq!(groups[0][1].text, "lo");
        assert_eq!(groups[1].len(), 1);
        assert_eq!(groups[1][0].text, "world");
    }

    #[test]
    fn romanized_syllables_split_word_boundaries_and_fall_back_to_line() {
        let jp_syls = vec![
            SyllableProgress {
                text: "夜".into(),
                transliterated_text: Some("yoru ".into()),
                progress: 1.0,
                is_part_of_word: true,
            },
            SyllableProgress {
                text: "駆".into(),
                transliterated_text: Some("ka".into()),
                progress: 0.5,
                is_part_of_word: true,
            },
            SyllableProgress {
                text: "ける".into(),
                transliterated_text: Some("keru".into()),
                progress: 0.0,
                is_part_of_word: false,
            },
        ];
        let rom = romanized_syllables_for_display(&jp_syls, Some("yoru kakeru"))
            .expect("per-syllable romaji");
        assert_eq!(rom[0].text, "yoru");
        assert!(!rom[0].is_part_of_word);
        assert_eq!(rom[1].text, "ka");
        assert!(rom[1].is_part_of_word);
        assert_eq!(rom[2].text, "keru");
        assert!(!rom[2].is_part_of_word);

        let line_only = vec![
            SyllableProgress {
                text: "夜".into(),
                transliterated_text: None,
                progress: 1.0,
                is_part_of_word: true,
            },
            SyllableProgress {
                text: "に".into(),
                transliterated_text: None,
                progress: 0.0,
                is_part_of_word: false,
            },
        ];
        let fallback =
            romanized_syllables_for_display(&line_only, Some("yoru ni")).expect("line fallback");
        assert_eq!(fallback.len(), 1);
        assert_eq!(fallback[0].text, "yoru ni");
        assert!((fallback[0].progress - 0.5).abs() < 1e-6);
    }
}
