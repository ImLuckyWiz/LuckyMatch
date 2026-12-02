# LuckyMatch — Cached Lyrics Source Attribution & Manual Refresh Plan

This document outlines the planned changes across `luckymatch-core`, `luckymatch-ffi`, `luckymatch-cli`, **Desktop (Windows GPUI)**, and **Android (Jetpack Compose)** so that cached lyrics preserve and display their original provider, integrate directly with the provider selector, and can be manually refreshed on demand.

---

## 1. Problem Statement

1. **Misleading `"Cache"` provider label:**
   Currently, `save_cache()` ([crates/luckymatch-core/src/lyrics/cache.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lyrics/cache.rs#L100-L111)) writes only `Type`, `SongWriters`, and `Content` to disk. When `load_cache()` reads it back, `run_waterfall_with_endpoints()` ([crates/luckymatch-core/src/lyrics/waterfall.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lyrics/waterfall.rs#L280-L294)) hardcodes `source: LyricsSource::Cache`. As a result, the UI displays `Cache • Syllable` instead of the actual provider (e.g. `Spicy Lyrics • Syllable`).
2. **Duplicate / disconnected provider selection:**
   Because `LyricsSource::Cache` is treated as a separate source from `LyricsSource::SpicyLyrics` (or `Amll`, `NetEase`, `LrcLib`), `store.available` (Desktop) and `cachedLyricsBySource` (Android) store the cached result under `Cache`. The provider selector does not know the lyrics came from Spicy Lyrics, so the user can click `Spicy Lyrics` again and trigger a redundant network fetch for the exact same lyrics.
3. **No manual refresh:**
   There is no way to force-refresh lyrics from the network and overwrite the local cache when a provider updates its lyrics or when the user wants a fresh fetch.

---

## 2. Core Changes (`crates/luckymatch-core`)

### 2.1 Track Cache Origin on `LyricsResult`
- **File:** [crates/luckymatch-core/src/lyrics/model.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lyrics/model.rs#L55-L81)
- Add `#[serde(default)] pub from_cache: bool` to `LyricsResult`.
  - Live network/custom results set `from_cache: false`.
  - Results loaded from disk cache set `from_cache: true` and `source` to the original `LyricsSource` stored in the cache file.
- **Quality scoring (`LyricsResult::quality_score`):**
  - Since `result.source` is now the real provider (`SpicyLyrics`, `Amll`, `NetEase`, `LrcLib`), a cached `SpicyLyrics` syllable result naturally scores `90`, cached `Amll` scores `85`, etc.
  - Keep `LyricsSource::Cache` in the enum as a **legacy fallback only** for older cache files on disk that do not yet have a `"Source"` field (so existing cache files continue to load without breaking).

### 2.2 Persist `"Source"` in Cache JSON
- **File:** [crates/luckymatch-core/src/lyrics/cache.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lyrics/cache.rs#L89-L111)
- Update `save_cache(cache_dir: &Path, key: &str, doc: &LyricsDocument, source: LyricsSource)`:
  - Add a `"Source"` string field to the serialized JSON (e.g. `"SpicyLyrics"`, `"Amll"`, `"NetEase"`, `"LrcLib"`).
  - Keep `LyricsDocument::to_cache_json()` / `from_spicy_or_cache_json()` compatible with `LuckySpotifyQueue` and Spicy Lyrics API `Body` JSON.
- Update `load_cache(cache_dir: &Path, key: &str) -> Option<(LyricsDocument, LyricsSource)>`:
  - Read the optional `"Source"` string from the JSON and map it back to `LyricsSource` (`SpicyLyrics`, `Amll`, `NetEase`, `LrcLib`).
  - If `"Source"` is missing (legacy cache file), fall back to `LyricsSource::Cache`.
- Update all `save_cache(...)` call sites in [crates/luckymatch-core/src/lyrics/waterfall.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lyrics/waterfall.rs) to pass `result.source`.

### 2.3 Cache-Bypassing Waterfall & Provider Refresh
- **Files:** [crates/luckymatch-core/src/lyrics/waterfall.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lyrics/waterfall.rs), [crates/luckymatch-core/src/lib.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lib.rs)
- Add a `bypass_cache: bool` option (or dedicated `fetch_lyrics_streaming_fresh` / `refresh_lyrics` helpers):
  - When `bypass_cache` is `true`, skip Step 2 (`load_cache`) in `run_waterfall_with_endpoints()` so providers are queried live and `save_cache()` overwrites the cache file with the fresh result (`from_cache: false`).
- Update `fetch_lyrics_for_provider` (or add `save_to_cache: bool` / `refresh_lyrics_for_provider`):
  - When refreshing a specific provider directly (or fetching a provider on demand), optionally write the fetched result to `cache_dir` with its `LyricsSource` so subsequent plays load the refreshed version from cache.

---

## 3. Desktop Changes (`crates/luckymatch-desktop`)

### 3.1 Backend (`crates/luckymatch-desktop/src/backend.rs`)
- Because cached results now carry their real `LyricsSource` (e.g. `LyricsSource::SpicyLyrics`) and `from_cache: true`:
  - `store.available` (`HashMap<LyricsSource, LyricsResult>`) automatically keys the cached result under `SpicyLyrics` instead of `Cache`.
  - Clicking `Spicy Lyrics` in the provider menu immediately uses the already-loaded result instead of re-fetching.
- Add `BackendCommand::RefreshLyrics { source: Option<LyricsSource> }`:
  - If `source` is `Some(src)` (a specific provider is currently pinned), fetch `src` live, save it to disk cache, update `store.available`, and emit `BackendEvent::LyricsUpdated { result, force_replace: true }` with `from_cache: false`.
  - If `source` is `None` (`Auto (Best)` mode), clear/ignore the in-memory cached entry for the current check and run the waterfall with `bypass_cache = true`, saving the best live result to cache and emitting `LyricsUpdated` with `from_cache: false`.
- Emit a refreshing state (e.g. `BackendEvent::LyricsRefreshing(bool)` or `LyricsProviderFetching`) so the UI can show a loading indicator while refreshing.

### 3.2 UI (`crates/luckymatch-desktop/src/app_view.rs`)
- **Header Source Pill (`render_header` / `source_pill_label`):**
  - Display the real provider first: e.g. `Spicy Lyrics • Syllable ▾` (falling back to `Cache • Syllable ▾` only for legacy cache files without `"Source"`).
  - When `lyrics.from_cache` is `true`, render a subtle, compact `"Cached"` badge/tag right next to the provider pill (e.g. muted pill `Cached`). Once refreshed, `from_cache` becomes `false` and the `"Cached"` badge disappears.
- **Provider Selector Menu:**
  - The active highlight / dot now sits directly on the actual provider (e.g. `Spicy Lyrics`) when loaded from cache.
- **Refresh Lyrics Button:**
  - Add a **"Refresh lyrics"** (`↻`) icon button right next to the source pill in `render_header()` (and/or a `"↻ Refresh lyrics"` action row inside the provider dropdown menu).
  - Clicking it dispatches `BackendCommand::RefreshLyrics { source: self.selected_provider }` to fetch live lyrics and update the cache.
  - Respect `hide_overlay_badges` in compact/overlay mode so the minimal floating overlay stays clean.

---

## 4. FFI & Android Changes (`crates/luckymatch-ffi` & `android/`)

### 4.1 UniFFI Bridge (`crates/luckymatch-ffi/src/lib.rs`)
- Add `pub from_cache: bool` to `FfiLyricsResult` and map it from `LyricsResult::from_cache`.
- Expose `refresh_lyrics(...)` (runs the waterfall with `bypass_cache = true`) and/or `refresh_lyrics_from_source(..., source: FfiLyricsSource)` (fetches live and updates cache) on `LuckyMatchClient`.
- Regenerate Kotlin bindings (`luckymatch_ffi.kt`) and Android `.so` libraries via `scripts/build-android-rust.ps1`.

### 4.2 Android ViewModel & UI
- **File:** [LuckyMatchViewModel.kt](file:///d:/Lucky/Coding/LuckyMatch/android/app/src/main/java/com/luckymatch/app/ui/LuckyMatchViewModel.kt)
  - Because `fetched.source` from cache is now the real `FfiLyricsSource` (e.g. `SPICY_LYRICS`), `cachedLyricsBySource` automatically maps it to `SPICY_LYRICS` and avoids redundant fetches when `Spicy Lyrics` is tapped.
  - Add `refreshLyrics()` on `LuckyMatchViewModel`:
    - Uses `selectedLyricsSource` if pinned (calling `refreshLyricsFromSource`), or `refreshLyrics` if in `Auto (Best)` mode.
    - Updates `lyrics`, `cachedLyricsBySource`, `syncSnapshot`, and `lyricsCacheCount`.
- **File:** [KaraokeScreen.kt](file:///d:/Lucky/Coding/LuckyMatch/android/app/src/main/java/com/luckymatch/app/ui/KaraokeScreen.kt)
  - In `TrackHeader`:
    - Show the real provider in the pill (`Spicy Lyrics • Syllable`).
    - When `lyrics.fromCache == true`, display a small `"Cached"` chip/label next to the provider pill.
    - Add a compact `"Refresh"` icon button (`Icons.Default.Refresh`) next to the provider pill (and/or a `"Refresh lyrics"` item in the provider `DropdownMenu`) wired to `onRefreshLyrics`.

---

## 5. CLI Changes (`crates/luckymatch-cli`)

- **File:** [crates/luckymatch-cli/src/karaoke.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-cli/src/karaoke.rs#L285-L294)
- Display `source_name(result.source)` with a `" (Cached)"` suffix when `result.from_cache` is `true`.

---

## 6. Verification Plan

1. **Unit Tests (`luckymatch-core`):**
   - `save_cache` + `load_cache` round-trip preserves `LyricsSource` (e.g. `SpicyLyrics`, `Amll`, `NetEase`, `LrcLib`).
   - Legacy cache JSON without `"Source"` still loads with `LyricsSource::Cache` and `from_cache: true`.
   - `run_waterfall_with_endpoints` with `bypass_cache = true` skips disk cache, fetches live, and overwrites the cache file with the new `"Source"`.
2. **Desktop Tests (`luckymatch-desktop`):**
   - `lyrics_store` populates `available` under the cached result's real `LyricsSource` (e.g. `SpicyLyrics`) and `SelectLyricsProvider(Some(SpicyLyrics))` resolves immediately without re-fetching.
   - `RefreshLyrics` triggers a live fetch and emits `LyricsUpdated` with `from_cache: false`.
3. **Build & Test:**
   - `cargo test --workspace`
   - Rebuild Android FFI + APK (`scripts/build-android-rust.ps1` and `./gradlew assembleDebug` in `android/`).
