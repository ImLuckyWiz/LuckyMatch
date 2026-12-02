# LuckyMatch — Lyrics Gap Indicator & Customization Settings Plan

This document outlines the implementation plan for bringing the customizable **Lyrics Gap Indicator** prototype (`Dots`, `Wave`, `Ring`, `Bar`, plus countdown/cue/direction/warning/accessibility options) into LuckyMatch across **`luckymatch-core`**, **`luckymatch-ffi`**, **Desktop (Windows GPUI)**, **Android (Jetpack Compose)**, and **`luckymatch-cli`**, alongside a redesigned **Customization** tab in Settings with a live mini-preview.

---

## 1. Prototype Analysis vs. Current LuckyMatch

| Aspect | Current LuckyMatch | New Design (from Prototype) |
|---|---|---|
| **Gap timing** | Active line holds for `hold_gap_sec` (default `2.5s`), *then* dots appear — even on a 3s pause (dots flash for 0.5s) or after the last line | Checks `next_start - prev_end >= min_gap_sec` up front. When qualified, waits a short `0.5s` lead-in after the previous line ends, then runs progress cleanly across `[prev_end + 0.5s, next_start]` |
| **Intro & Outro** | Before line 0 always shows dots; after the last line also shows dots indefinitely | **Intro** (`[0, line[0].start_time]`) is gated by `show_intro` and `min_gap_sec`. **Outro** (after the last line, with no next line) never shows a countdown indicator; the finished final line gently dims |
| **Stage placement** | Rendered at the very top of the lyrics `Column` (above past lines) | Inserted **inline** directly between the finished line and the upcoming line (or above line 0 during an intro), with smooth height/opacity expand & collapse |
| **Visual styles** | Single sine-wave 3-dot animation | **4 styles**: `Dots` (3 progressive-fill circles), `Wave` (5 bouncing progressive-fill dots), `Ring` (conic arc + optional centered integer countdown), `Bar` (sleek pill loading bar) |
| **Readiness cues** | None | Optional **Countdown number** (`3.2s` beside Dots/Wave/Bar, integer inside Ring), **3-2-1 cue** (last `3.0s`), **Warning pulse** (warm `#FF9A3D` + gentle breathe in last `1.5s`), **Direction** (`Fills up` vs. `Empties`) — **no text phrases** that could be mistaken for lyrics |
| **Accessibility** | Always animated | **Reduce motion** disables wave bounce, warning breathe pulse, and long transitions |

---

## 2. Cross-Platform Architecture

```mermaid
flowchart LR
    Core["luckymatch-core (sync/clock.rs)"]
    FFI["luckymatch-ffi (UniFFI)"]
    Desktop["luckymatch-desktop (GPUI)"]
    Android["android (Jetpack Compose)"]
    CLI["luckymatch-cli (Terminal)"]

    Core -->|"SyncSnapshot + ActiveGap"| Desktop
    Core -->|"SyncSnapshot + ActiveGap"| CLI
    Core -->|"SyncSnapshot + ActiveGap"| FFI
    FFI -->|"FfiSyncSnapshot + FfiActiveGap"| Android
```

**Separation of concerns:**
- **`luckymatch-core`** owns gap detection, lead-in timing, progress (`0.0..=1.0`), remaining seconds, intro/interlude classification, and outro detection so all platforms stay 100% synchronized.
- **Desktop (GPUI)** and **Android (Compose)** own visual styling (`Dots` / `Wave` / `Ring` / `Bar`, `Fill` / `Empty`, countdown, 3-2-1 cue, warning pulse, size, alignment, accent, reduce motion) and persist user preferences locally.

---

## 3. Rust Core (`crates/luckymatch-core`)

### 3.1 Gap Types & Snapshot (`crates/luckymatch-core/src/sync/clock.rs`, `sync/mod.rs`, `lib.rs`)

Add shared constants and types:

```rust
pub const DEFAULT_MIN_GAP_SEC: f64 = 4.0;
pub const GAP_LEAD_IN_SEC: f64 = 0.5;
pub const GAP_WARNING_SEC: f64 = 1.5;
pub const GAP_CUE_SEC: f64 = 3.0;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum GapKind {
    Intro,
    Interlude,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct GapConfig {
    pub min_gap_sec: f64,   // Default: 4.0 (presets: 2.0, 4.0, 7.0)
    pub show_intro: bool,   // Default: true
    pub lead_in_sec: f64,   // Default: 0.5
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct ActiveGap {
    pub kind: GapKind,
    pub start_sec: f64,        // 0.0 for Intro; prev_end + effective_lead for Interlude
    pub end_sec: f64,          // next_line.start_time
    pub raw_duration_sec: f64, // next_line.start_time - prev_end
    pub progress: f64,         // ((pos_sec - start_sec) / (end_sec - start_sec)).clamp(0.0, 1.0)
    pub remaining_sec: f64,    // (end_sec - pos_sec).max(0.0)
    pub next_line_index: usize,
}
```

Extend `SyncSnapshot`:
- `pub gap: Option<ActiveGap>`
- `pub after_last_line: bool` (`true` when playback is past `effective_line_end(last) + lead_in_sec`)
- Keep `pub in_instrumental_gap: bool` set to `gap.is_some()` for backward compatibility.

Add `evaluate_lyrics_with_config(doc: &LyricsDocument, pos_sec: f64, config: GapConfig) -> SyncSnapshot` and retain `evaluate_lyrics(doc, pos_sec, hold_gap_sec)` as a thin wrapper.

### 3.2 Edge Cases
- **`LyricsKind::Static` or empty `doc.lines`**: Always return `gap = None`, `in_instrumental_gap = false`.
- **Intro (`active_index == None`)**: Open `GapKind::Intro` over `[0.0, first.start_time]` only if `config.show_intro && first.start_time >= config.min_gap_sec && pos_sec < first.start_time`. Otherwise `gap = None`, `focus_index = Some(0)`.
- **Inter-line silence (`idx + 1 < doc.lines.len()`)**:
  - `prev_end = effective_line_end(&doc.lines[idx])`, `next_start = doc.lines[idx + 1].start_time`, `raw_gap = next_start - prev_end`.
  - If `raw_gap >= config.min_gap_sec`: clamp `effective_lead = config.lead_in_sec.min((raw_gap * 0.25).max(0.0))` and set `gap_start = prev_end + effective_lead`.
  - While `pos_sec >= gap_start && pos_sec < next_start`, emit `GapKind::Interlude` with `next_line_index = idx + 1` and `focus_index = Some(idx + 1)`.
  - During the `[prev_end, gap_start)` grace period (or when `raw_gap < config.min_gap_sec`), keep `gap = None` and hold line `idx` cleanly with zero flicker.
- **Overlapping lines (`prev_end >= next_start`)**: `raw_gap <= 0.0`, so `gap = None` automatically.
- **Outro (`active_index == Some(last)`)**: No upcoming line → `gap = None`, `after_last_line = pos_sec > effective_line_end(last) + config.lead_in_sec` so the UI dims the finished last line cleanly.
- **Optional LRC precision improvement (`crates/luckymatch-core/src/lyrics/lrc.rs`)**: Currently `parse_lrc` skips empty `[mm:ss.xx]` lines and caps line `end_time` at `start_time + 7.0`. Using empty timestamp markers (common in LRC files before instrumental solos) to cap the preceding line's `end_time` will make gap bars much more accurate for LRCLIB tracks.

---

## 4. UniFFI Bridge (`crates/luckymatch-ffi`)

Update `crates/luckymatch-ffi/src/lib.rs`:
- Add `FfiGapKind` (`uniffi::Enum`), `FfiGapConfig` (`uniffi::Record`), and `FfiActiveGap` (`uniffi::Record` with `next_line_index: u32`).
- Add `pub gap: Option<FfiActiveGap>` and `pub after_last_line: bool` to `FfiSyncSnapshot`.
- Add `LuckyMatchClient::evaluate_sync_with_config(&self, doc: &FfiLyricsDocument, position_sec: f64, gap_config: FfiGapConfig) -> FfiSyncSnapshot` (keeping `evaluate_sync` for compatibility).
- Rebuild native `.so` libraries and regenerate `android/app/src/main/java/uniffi/luckymatch_ffi/luckymatch_ffi.kt` via `scripts/build-android-rust.ps1`.

---

## 5. Unified Settings Data Model & Migration

Keep identical semantics across **Desktop** (`crates/luckymatch-desktop/src/settings.rs` → `settings.json`) and **Android** (`android/app/src/main/java/com/luckymatch/app/data/SettingsStore.kt` → `SharedPreferences`):

| Setting | Type / Values | Default | Notes |
|---|---|---|---|
| `gap_indicator_enabled` | `bool` | `true` | Migrates from `show_instrumental_dots` |
| `gap_style` | `Dots \| Wave \| Ring \| Bar` | `Dots` | Keeps familiar 3-dot look by default, now with real fill progress |
| `gap_show_countdown` | `bool` | `false` | `3.2s` beside Dots/Wave/Bar, integer `4` inside Ring |
| `gap_show_cue` | `bool` | `false` | Bold `3` · `2` · `1` during last `3.0s` |
| `gap_direction` | `Fill \| Empty` | `Fill` | `q = if Fill { p } else { 1.0 - p }` |
| `gap_min_sec` | `f64` (`1.5..=10.0`) | `4.0` | Quick presets `2s / 4s / 7s` (migrates from `hold_gap_sec`) |
| `gap_show_intro` | `bool` | `true` | Controls gap display before line 0 |
| `gap_warning_pulse` | `bool` | `true` | Shifts to `#FF9A3D` + gentle breathe pulse in last `1.5s` |
| `gap_size` | `Small \| Medium \| Large` (`0.75× / 1.0× / 1.4×`) | `Medium` | Scales dot/ring/bar geometry and countdown/cue typography |
| `gap_alignment` | `Left \| Center` | `Left` | Aligns the gap row (optionally also lyrics lines — see Section 10) |
| `accent_preset` | `Dynamic \| Sky \| Violet \| Emerald \| Pink \| Amber` | `Dynamic` | Harmonizes with existing `dynamic_accent` album-art extraction (`#2F9BFF`, `#7C5CFF`, `#2BB673`, `#E8508A`, `#FF9A3D`) |
| `reduce_motion` | `bool` | `false` | Disables wave bounce, warning breathe pulse & long transitions (Android can respect system animator duration scale as default) |

### Backward-Compatible Migration
- **Desktop (`settings.json`)**: Add `#[serde(alias = "show_instrumental_dots")]` on `gap_indicator_enabled` and `#[serde(alias = "hold_gap_sec")]` on `gap_min_sec`. Clamp `gap_min_sec` to `1.5..=10.0`. If `dynamic_accent: false` was saved without `accent_preset`, map it to `AccentPreset::Sky`.
- **Android (`SharedPreferences`)**: On `SettingsStore.load()`, if the new keys (`gap_indicator_enabled`, `gap_min_sec`) are not present yet, read legacy `show_instrumental_dots` and `hold_gap_sec` so existing users keep their preferences seamlessly.

---

## 6. Settings UX Design — Adding a `Customization` Tab

### Why Reorganize Settings into Tabs?
Both Desktop (`settings_view.rs`) and Android (`SettingsScreen.kt`) currently stack all 4 cards into a single long scroll view, with API Keys taking up the top screen even though users configure them once. Adding ~10 gap indicator controls plus a live preview to the existing `Overlay & Appearance` / `Appearance & Lyrics` card would make Settings dense and hard to navigate.

### Recommended 3-Tab Layout (Desktop + Android Parity)

```mermaid
flowchart TD
    Settings["Settings (Desktop Modal / Android Screen)"]
    T1["Customization"]
    T2["General"]
    T3["Keys"]

    Settings --> T1
    Settings --> T2
    Settings --> T3

    T1 --> Preview["Live Mini-Preview Stage (looping fake clock + Replay)"]
    T1 --> GapCard["Pause Indicator Card (Master Toggle + Style + Options)"]
    T1 --> LyricsCard["Lyrics & Theme Card (Font Size, Bg Vocals, Accent, Reduce Motion)"]
    T1 --> OverlayCard["Desktop Only: Overlay Window Card (Opacity, Lines, Auto-hide, Badges)"]

    T2 --> PlaybackCard["Playback & Recognition (Default Source, Auto-Sync, Preferred Provider)"]
    T2 --> StorageCard["Storage & Updates (Custom Folder, Lyrics Cache, Version / Update)"]

    T3 --> KeysCard["Lyrics & Metadata Keys (Spotify ID/Secret, Spicy Lyrics API Key)"]
```

#### UX Details
1. **Tab Bar Placement**:
   - **Desktop (`settings_view.rs`)**: Compact pill tab strip (`Customization` | `General` | `Keys`) directly below the Settings header bar, stored in `LuckyMatchView.active_settings_tab: SettingsTab`.
   - **Android (`SettingsScreen.kt`)**: Material 3 `PrimaryTabRow` or pill segmented strip (`Customization` | `General` | `Keys`) right below the `TopAppBar`.
2. **Live Interactive Mini-Preview in `Customization`**:
   - Uses the **actual** `GapIndicator` component driven by a lightweight looping 7-second clock (`4.5s` simulated gap → `2.5s` sample lyric line, with small `Pause` / `Replay` controls).
   - Every tap on `Dots | Wave | Ring | Bar`, `Fill | Empty`, `S | M | L`, `Countdown`, `3-2-1 cue`, `Warning pulse`, or an accent swatch updates the preview immediately without needing a song playing.
   - On Desktop, keep `window.request_animation_frame()` active while `settings_open && active_settings_tab == SettingsTab::Customization` (unless preview is paused).
3. **Single Home for Pause Settings**:
   - Remove the old `Instrumental Gap Threshold` control from `Playback & Recognition` and fold it into the **Pause Indicator** card as `Minimum Pause` (`2s | 4s | 7s` presets, or compact slider with preset chips).
4. **Progressive Disclosure**:
   - Turning off `Enable Pause Indicator` collapses the style & behavior sub-controls cleanly.

*(Alternative if you prefer keeping a single-scroll Settings screen: replace the old `Show Instrumental Dots` toggle with a `"Pause Indicator →"` row that opens a dedicated sub-screen/sub-view containing the live preview and all pause controls. The 3-tab structure is recommended because it also cleanly houses Desktop's Overlay settings and future customization options like Romanization.)*

---

## 7. Lyrics Stage & Indicator Rendering

### 7.1 Inline Gap Placement
In both **Desktop** (`app_view.rs::render_lyrics_stage`) and **Android** (`LyricsComposables.kt::LyricsStage`):
- Render the gap indicator **inside the `for idx in start..end` loop directly before `idx == gap.next_line_index`** (instead of pinned above the whole lyrics column).
- **Expand/Collapse Animation**:
  - **Android**: Wrap in `AnimatedVisibility(visible = showGapHere, enter = expandVertically(...) + fadeIn(...), exit = shrinkVertically(...) + fadeOut(...))` (`400ms` normal, `150ms` when `reduceMotion` is enabled).
  - **Desktop**: Track `gap_open_progress: f32` damped smoothly per frame in `render()` (just like `visual_focus`), interpolating container height and opacity (or snapping quickly when `reduce_motion` is enabled).
- **Desktop Compact Overlay**: Multiply effective `sz` by `0.85` when `compact_mode == true` so `Large` never clips in compact floating windows.

### 7.2 Rendering Spec for the 4 Styles
Let:
- `q = if Fill { gap.progress } else { 1.0 - gap.progress }` (`0.0..=1.0`)
- `urgent = warning_pulse && gap.remaining_sec <= 1.5`
- `sz = match size { Small => 0.75, Medium => 1.0, Large => 1.4 }`
- `color = if urgent { #FF9A3D } else { active_accent }`

1. **Dots (`3` circles)**:
   - Each slot `i ∈ 0..3`: dim base circle (`14 * sz`, `white @ 18%`), inner circle in `color` with `f = clamp(q * 3.0 - i, 0.0, 1.0)`, diameter scaled by `f`, alpha `0.30 + 0.70 * f`.
   - When `urgent && !reduce_motion`: gentle breathe scale (`1.0 → 1.18 → 1.0`, `0.5s` period).
2. **Wave (`5` dots)**:
   - Each dot `i ∈ 0..5`: circle (`14 * sz`) in `color` with alpha `0.25 + 0.75 * f` (`f = clamp(q * 5.0 - i, 0.0, 1.0)`).
   - Vertical bounce offset: `y = if reduce_motion { 0.0 } else { -|sin(pos_sec * 4.0 - i * 0.8)| * 9.0 * sz }`.
3. **Ring (`44 * sz` diameter)**:
   - **Android Compose**: `Canvas` drawing a dim track circle + `drawArc(startAngle = -90f, sweepAngle = 360f * q, useCenter = false, style = Stroke(width = 4.5.dp * sz, cap = StrokeCap.Round))`, with optional centered `ceil(remaining_sec)` integer when `show_countdown` is on.
   - **Desktop GPUI**: `gpui::canvas` using `PathBuilder::stroke(px(4.5 * sz))` with a 48-segment circular arc from `-90°` by `360° * q` over a dim full circle track, plus a centered GPUI text child for `ceil(remaining_sec)`.
   - When `urgent && !reduce_motion`: gentle breathe scale.
4. **Bar (`height = 8 * sz`, full width)**:
   - Full-width rounded pill track (`white @ 14%`) with inner fill width `q * 100%` in `color`.
5. **Optional Numeric Overlays (Zero Prose)**:
   - **Countdown (`show_countdown && style != Ring`)**: Tabular monospace `"{remaining:.1}s"` (e.g. `2.4s`) in dimmed white so numbers never jitter horizontally.
   - **3-2-1 Cue (`show_cue && remaining_sec <= 3.0`)**: Bold `3`, `2`, `1` (`ceil(remaining_sec).clamp(1, 3)`) in `color` (`28 * sz`).

### 7.3 CLI Upgrade (`crates/luckymatch-cli/src/karaoke.rs`)
Use `snap.gap` to replace the static `"··· instrumental / waiting ···"` line with a clean ASCII progress bar + remaining time (e.g. `[██████░░░░] 2.1s`), turning yellow in the last `1.5s`.

---

## 8. File Touchlist

| Layer | Files |
|---|---|
| **Rust Core** | `crates/luckymatch-core/src/sync/clock.rs`, `crates/luckymatch-core/src/sync/mod.rs`, `crates/luckymatch-core/src/lib.rs`, optional `crates/luckymatch-core/src/lyrics/lrc.rs` |
| **Rust FFI** | `crates/luckymatch-ffi/src/lib.rs` + regenerated `android/app/src/main/java/uniffi/luckymatch_ffi/luckymatch_ffi.kt` & `android/app/src/main/jniLibs/` |
| **Desktop (GPUI)** | `crates/luckymatch-desktop/src/settings.rs`, `crates/luckymatch-desktop/src/settings_view.rs`, `crates/luckymatch-desktop/src/app_view.rs`, new `crates/luckymatch-desktop/src/gap_indicator.rs` |
| **Android (Compose)** | `android/app/src/main/java/com/luckymatch/app/data/SettingsStore.kt`, `android/app/src/main/java/com/luckymatch/app/ui/LuckyMatchViewModel.kt`, `android/app/src/main/java/com/luckymatch/app/ui/KaraokeScreen.kt`, `android/app/src/main/java/com/luckymatch/app/ui/LyricsComposables.kt`, `android/app/src/main/java/com/luckymatch/app/ui/SettingsScreen.kt`, new `android/app/src/main/java/com/luckymatch/app/ui/GapIndicator.kt` |
| **CLI** | `crates/luckymatch-cli/src/karaoke.rs` |

---

## 9. Phased Execution & Verification

1. **Phase 1 — Rust Core, FFI & CLI**:
   - Implement `GapConfig`, `ActiveGap`, `GapKind`, `evaluate_lyrics_with_config`, and FFI record/enum mappings.
   - Add unit tests in `clock.rs` (intro on/off, short gap ignored, 0.5s lead-in delay, mid-gap progress/remaining, outro has `gap = None` & `after_last_line = true`, static lyrics ignored, overlapping lines safe) and `luckymatch-ffi/src/lib.rs`.
   - Verify: `cargo test --workspace`.
2. **Phase 2 — Desktop (GPUI)**:
   - Add new settings structs/enums, serde migration aliases, clamping, and round-trip JSON tests in `settings.rs`.
   - Build `gap_indicator.rs` (all 4 styles + live mini-preview widget).
   - Update `app_view.rs` for inline gap placement, smooth expand/collapse, and accent/reduce-motion support.
   - Refactor `settings_view.rs` into the 3-tab modal (`Customization` | `General` | `Keys`).
   - Verify: `cargo test -p luckymatch-desktop` and manual visual check in both Full and Compact Overlay modes.
3. **Phase 3 — Android (Kotlin / Compose)**:
   - Run `scripts/build-android-rust.ps1` to rebuild `.so` binaries and regenerate UniFFI Kotlin bindings.
   - Update `SettingsStore.kt` (new fields + legacy migration) and `LuckyMatchViewModel.kt` (`evaluateSyncWithConfig` + accent preset handling).
   - Build `GapIndicator.kt` and update `LyricsComposables.kt` (`AnimatedVisibility` inline gap slot) and `KaraokeScreen.kt`.
   - Refactor `SettingsScreen.kt` into the 3-tab screen (`Customization` | `General` | `Keys`) with live preview.
   - Verify: `.\gradlew.bat :app:compileDebugKotlin :app:assembleDebug` from `android/`.

---

## 10. Finalized Decisions

1. **Settings Layout**: Implemented the **3-tab Settings (`Customization` | `General` | `Keys`)** with a live looping mini-preview at the top of `Customization` on both Desktop (GPUI) and Android (Jetpack Compose).
2. **Alignment Scope**: Added both **Indicator Alignment (`Left | Center`)** and **Lyrics Alignment (`Default (Duets) | Center`)**, so duet `opposite_aligned` lines remain preserved by default while users can opt into centered lyrics.
3. **Accent Swatches vs. Dynamic Album Accent**: Implemented a unified Accent Color picker supporting **Dynamic (Album)**, **5 fixed swatches** (`Sky`, `Violet`, `Emerald`, `Pink`, `Amber`), and **Custom** (`#RRGGBB` hex input).
4. **Minimum Pause Control**: Combined quick preset pills (`2s | 4s | 7s`) with fine adjustment (`±0.5s` stepper on Desktop, `0.5s`-stepped slider on Android).
