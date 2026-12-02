# LuckyMatch — Lyrics Provider Fallback, Manual Selector, Overlay Opacity & Settings Plan

This document outlines the planned upgrades across `luckymatch-core`, `luckymatch-ffi`, **Desktop (Windows GPUI)**, and **Android (Jetpack Compose)**.

---

## 1. Alternate Spotify Track ID Fallback (Desktop + Android)

### Problem
When Shazam matches a secondary release (such as a `12" Singles` compilation, deluxe edition, or regional reissue), `SpotifyResolver::resolve()` stops at the first ISRC hit. If Spicy Lyrics or AMLL only has `Syllable` karaoke lyrics under the primary album's Spotify Track ID (and returns `404` or `Line` for the secondary release's ID), LuckyMatch falls back to lower-quality or incomplete `NetEase` lyrics.

### Design
1. **`crates/luckymatch-core/src/metadata/spotify.rs`**
   - Add `alternate_track_ids: Vec<String>` to `SpotifyTrackInfo`.
   - Even when an ISRC match succeeds, run a lightweight `title + primary_artist` search (up to 5 results) and collect up to 3–4 deduplicated matching Spotify Track IDs (matching cleaned title + primary artist) as `alternate_track_ids`.
2. **`crates/luckymatch-core/src/lyrics/waterfall.rs`**
   - Add `alternate_spotify_ids: Vec<String>` to `LyricsQuery`.
   - In `run_waterfall()`:
     - For **Spicy Lyrics** and **AMLL**, if the primary `spotify_track_id` returns `404` or non-`Syllable` (`Line`/`Static`), iterate through `alternate_spotify_ids` until a `Syllable` result is found.
     - Keep the primary `Line` result as a fallback if no alternate ID yields `Syllable`.
     - Save any upgraded `Syllable` result under the primary `cache_key_for_query(&query)` so future plays hit the local cache immediately.

---

## 2. Manual Lyrics Provider Selector (Desktop + Android)

### Goal
Allow users to click the lyrics source pill (e.g. `Spicy Lyrics • Syllable`, `NetEase • Syllable`) to inspect available providers for the current song and manually switch between them.

### Design
1. **`crates/luckymatch-core`**
   - Add `fetch_lyrics_for_provider(query: &LyricsQuery, source: LyricsSource) -> Option<LyricsResult>` on `LuckyMatchEngine` ([lib.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lib.rs)) and [waterfall.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lyrics/waterfall.rs):
     - Queries the requested `LyricsSource` (`Custom`, `SpicyLyrics`, `Amll`, `NetEase`, `LrcLib`) directly, bypassing `best_score` short-circuits and `Cache` overrides.
   - Keep `fetch_lyrics_streaming` emitting all discovered results (or add an optional `include_all_candidates` mode) so the UI can populate a per-track map of already-fetched providers without redundant network calls.

2. **`crates/luckymatch-desktop`**
   - **`backend.rs`**:
     - Add `BackendCommand::SelectLyricsProvider(Option<LyricsSource>)` (`None` = `Auto (Best)`).
     - Maintain `available_lyrics: HashMap<LyricsSource, LyricsResult>` for the active track and `pinned_provider: Option<LyricsSource>` (reset to `None` whenever `!same_song`).
     - Add `force_replace: bool` to `BackendEvent::LyricsUpdated` (or a dedicated `LyricsProviderSelected` event) so manual selection can switch to a lower-scoring provider (e.g., `Spicy Lyrics • Line` over `NetEase • Syllable`).
   - **`app_view.rs`**:
     - Make the source pill in `render_header()` clickable to open an inline provider menu:
       - `Auto (Best)`
       - `Spicy Lyrics`
       - `AMLL TTML`
       - `NetEase`
       - `LRCLIB`
       - `Custom`
     - Show each provider's already-fetched type (`Syllable` / `Line` / `Static`) or `"Fetch"` if not yet queried.

3. **`crates/luckymatch-ffi` & `android/`**
   - **`crates/luckymatch-ffi/src/lib.rs`**:
     - Add `fetch_lyrics_from_source(title, artist, spotify_track_id, isrc, duration_ms, alternate_spotify_ids, source: FfiLyricsSource) -> Option<FfiLyricsResult>` to `LuckyMatchClient`.
     - Regenerate UniFFI Kotlin bindings (`luckymatch_ffi.kt`) and `.so` libraries via `scripts/build-android-rust.ps1`.
   - **`LuckyMatchViewModel.kt` & `KaraokeScreen.kt`**:
     - Add `selectedLyricsSource: FfiLyricsSource?` and `cachedLyricsBySource: Map<FfiLyricsSource, FfiLyricsResult>` to `LuckyMatchUiState`.
     - Make the `TrackHeader` source badge clickable to open a provider picker (`DropdownMenu` / `ModalBottomSheet`).

---

## 3. Desktop-Exclusive: Window Opacity, Overlay Customization & Settings Page (`crates/luckymatch-desktop`)

### 3.1 Window Opacity / Transparency
- **`crates/luckymatch-desktop/src/win32_window.rs`**:
  - Add `set_window_opacity(window: &gpui::Window, opacity: f32)` using Win32 `GetWindowLongW` / `SetWindowLongW` (`GWL_EXSTYLE` + `WS_EX_LAYERED`) and `SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha_u8, LWA_ALPHA)`.
  - Clamp opacity to a safe visible range (`0.30..=1.0`, i.e., 30%–100%) so the window can never become completely invisible.
- **`app_view.rs`**:
  - Support separate **Full Mode Opacity** (default `1.0`) and **Overlay Mode Opacity** (e.g. default `0.85`), applying the appropriate opacity automatically when toggling between Full and Overlay mode (`toggle_compact`) or adjusting the slider in Settings.

### 3.2 Enhanced Overlay Mode Customization
Currently, Overlay mode (`compact_mode`) hardcodes `prev_count = 0, next_count = 1`, window height `250px`, and always shows the header + controls.
- Make Overlay mode customizable:
  - **Visible lines**: Configurable previous lines (`0..2`, default `0`) and upcoming lines (`1..3`, default `1`), auto-adjusting window height or spacing cleanly.
  - **Lyrics font size scale**: Configurable scale (`0.8x` to `1.4x`).
  - **Auto-hide bottom controls in Overlay mode** (optional toggle): Show controls on window hover, keeping only clean floating lyrics when idle.
  - **Hide offset/source badges in Overlay mode** (optional toggle) for a minimal floating look.
  - **Quick opacity +/- or slider** accessible from Settings (and optionally a subtle quick-toggle in Overlay mode).

### 3.3 Desktop Settings Page / Modal
- **Trigger**: Add a **Settings** (`⚙`) button in `render_titlebar()` (next to `Overlay` and `Pin`), plus keyboard shortcut `,` or `S`.
- **Settings View (`settings_open: bool` in `LuckyMatchView`)**:
  - **Lyrics & Metadata Keys**:
    - `Spotify Client ID`
    - `Spotify Client Secret` (masked)
    - `Spicy Lyrics API Key` (masked)
    - Save directly to `%APPDATA%\LuckyMatch\config.json` (or repo `config.json` in dev mode) and send `BackendCommand::ReloadConfig` so `LuckyMatchEngine` hot-reloads credentials without restarting the app.
  - **Overlay & Appearance**:
    - `Overlay Opacity` slider (`30% – 100%`)
    - `Full Window Opacity` slider (`50% – 100%`)
    - `Overlay Lyrics Lines` (Prev `0–2` / Next `1–3`)
    - `Lyrics Font Size` (`Small` / `Normal` / `Large`)
    - `Show Background Vocals` toggle
    - `Show Instrumental Dots` toggle
    - `Auto-hide Controls in Overlay` toggle
    - `Dynamic Album Accent Color` toggle
  - **Playback & Recognition**:
    - `Default Capture Source` (`System Audio` / `Microphone`)
    - `Auto-Sync on Launch` toggle
    - `Preferred Lyrics Provider` (`Auto (Best)` or specific provider)
    - `Instrumental Gap Threshold` (`hold_gap_sec`, `1.0s – 5.0s`, default `2.5s`)
  - **Storage & Updates**:
    - `Open Custom Lyrics Folder` (`lyrics_custom`)
    - `Clear Lyrics Cache` button (with cached file count)
    - `Current Version` + `Check for Updates` button
- **Persistence**:
  - Store desktop UI/playback settings in `%APPDATA%\LuckyMatch\settings.json` (separate from `config.json` credentials) and load on startup.

---

## 4. Android: Full-Page Settings Screen & Expanded Customization (`android/`)

### Goal
Upgrade `SettingsSheet.kt` from an overlay `ModalBottomSheet` popup into a dedicated full-screen **Settings page** with organized sections and richer customization parity.

### Design
1. **Navigation / Screen Structure (`KaraokeScreen.kt` & new `SettingsScreen.kt`)**
   - Replace `ModalBottomSheet` in `SettingsSheet.kt` with a full-screen `SettingsScreen` composable (with `Scaffold` + `TopAppBar` back arrow, matching the app's dark/accent gradient theme, and hardware back button support via `BackHandler`).
   - Show/hide `SettingsScreen` cleanly from `KaraokeScreen` when tapping the Settings gear icon.

2. **Expanded Android Settings Categories**
   - **Lyrics & Metadata Keys**:
     - `Spotify Client ID`, `Spotify Client Secret`, `Spicy Lyrics API Key` (with show/hide toggle and Save button).
   - **Appearance & Lyrics**:
     - `Lyrics Font Size` (`Small` / `Normal` / `Large` or slider)
     - `Show Background Vocals` toggle
     - `Show Instrumental Dots` toggle
     - `Dynamic Album Accent Color` toggle
   - **Playback & Recognition**:
     - `Default Capture Source` (`Microphone` / `Internal Audio`)
     - `Auto-Sync Default` toggle
     - `Preferred Lyrics Provider` (`Auto (Best)` / `Spicy Lyrics` / `AMLL` / `NetEase` / `LRCLIB`)
     - `Instrumental Gap Threshold` (`hold_gap_sec`, `1.0s – 5.0s`, default `2.5s`)
   - **Storage & App Updates**:
     - `Clear Lyrics Cache` button (clears `context.cacheDir/lyrics`)
     - `App Updates` section (`Current version`, `Check`, `Download`, `Install`)

3. **Persistence (`CredentialsStore.kt` / `SettingsStore.kt`)**
   - Persist all new preferences in `SharedPreferences` alongside credentials and apply them reactively in `LuckyMatchViewModel` and `KaraokeScreen` / `LyricsComposables.kt`.

---

## 5. Swarm / Orchestrator Execution Structure

To execute this plan with `/swarm` using parallel agents without file conflicts or broken cross-crate APIs, run it in **3 phases**:

### Phase 1 — Core & FFI Contract (`core-ffi-dev`)
*Must complete and land first because Desktop and Android both depend on these types and functions.*
- **Worker**: `core-ffi-dev` (`workspace: "inherit"`)
- **Owns**:
  - `crates/luckymatch-core/src/**`
  - `crates/luckymatch-ffi/src/**`
  - `scripts/build-android-rust.ps1` (run to regenerate `android/app/src/main/java/uniffi/luckymatch_ffi/luckymatch_ffi.kt` and `jniLibs/*.so`)
- **Tasks**:
  1. Add `alternate_track_ids` to `SpotifyTrackInfo` and `alternate_spotify_ids` to `LyricsQuery`, plus alternate-ID fallback in `run_waterfall`.
  2. Add `fetch_lyrics_for_provider` to `LuckyMatchEngine` and `waterfall.rs`.
  3. Expose `fetch_lyrics_from_source` (and `alternate_spotify_ids`) in `crates/luckymatch-ffi/src/lib.rs`, and regenerate Android UniFFI bindings + `.so` libraries.
- **Done criteria**: `cargo test -p luckymatch-core -p luckymatch-ffi` passes and regenerated `luckymatch_ffi.kt` compiles cleanly.

### Phase 2 — Parallel Platform Implementation (`desktop-dev` + `android-dev`)
*Spawn both workers in parallel with `workspace: "share"` so each has its own isolated working copy.*

- **Worker A**: `desktop-dev` (`workspace: "share"`)
  - **Owns**: `crates/luckymatch-desktop/src/**`
  - **Tasks**:
    1. `win32_window.rs`: Add `set_window_opacity(window, opacity)` via `WS_EX_LAYERED` + `SetLayeredWindowAttributes`.
    2. `backend.rs`: Add `SelectLyricsProvider`, `ReloadConfig`, per-track `available_lyrics` map, and `force_replace` lyrics event handling.
    3. `app_view.rs` (+ optional `settings_view.rs`): Add Desktop Settings modal (API keys, opacity sliders, overlay line counts, font size, playback/recognition defaults, cache/custom folder actions), clickable lyrics provider pill, and overlay auto-hide/transparency behavior.
    4. Persist desktop UI settings to `%APPDATA%\LuckyMatch\settings.json` and API keys to `config.json`.
  - **Done criteria**: `cargo test -p luckymatch-desktop` and `cargo build -p luckymatch-desktop` pass.

- **Worker B**: `android-dev` (`workspace: "share"`)
  - **Owns**: `android/app/src/main/java/com/luckymatch/app/**`
  - **Tasks**:
    1. `CredentialsStore.kt` (or new `SettingsStore.kt`): Persist font size, background vocals toggle, instrumental dots toggle, dynamic accent toggle, default source, auto-sync default, `hold_gap_sec`, and preferred lyrics provider.
    2. `LuckyMatchViewModel.kt`: Add `selectedLyricsSource`, `cachedLyricsBySource`, `selectLyricsProvider()`, `clearLyricsCache()`, and reactive settings state.
    3. `SettingsScreen.kt` (replaces `SettingsSheet.kt` popup): Full-screen `Scaffold` + `TopAppBar` + `BackHandler` settings page with all sections.
    4. `KaraokeScreen.kt` & `LyricsComposables.kt`: Wire full-screen Settings navigation, clickable provider selector on `TrackHeader`, and appearance/playback settings.
  - **Done criteria**: `.\gradlew.bat :app:compileDebugKotlin` succeeds.

### Phase 3 — Merge & Verification (`coordinator` + `verifier`)
1. **Coordinator**: Land/merge `desktop-dev` and `android-dev` changes into the main working copy (zero overlapping files expected) and kill finished workers.
2. **Worker**: `verifier` (`workspace: "inherit"`)
   - Runs `cargo test --workspace`
   - Runs `cargo build -p luckymatch-desktop`
   - Runs `.\gradlew.bat :app:compileDebugKotlin` (and `:app:assembleDebug` if SDK/NDK is ready)
   - Reports pass/fail results and any remaining warnings.

