# LuckyMatch — Romanization & Transliteration Plan (Japanese, Korean, Chinese)

This document outlines the plan to add **Romaji (Japanese)**, **Revised Romanization (Korean)**, and optional **Pinyin (Chinese)** support across `luckymatch-core`, `luckymatch-ffi`, **Desktop (Windows GPUI)**, **Android (Jetpack Compose)**, and **CLI**.

---

## Current State

- [model.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lyrics/model.rs) already includes `transliterated_text: Option<String>` on both `Syllable` and `LyricsLine`, along with JSON serialization/deserialization.
- [ttml.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lyrics/ttml.rs) already parses `x-roman` spans from AMLL TTML files into `transliterated_text`.
- [crates/luckymatch-ffi/src/lib.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-ffi/src/lib.rs) already exposes `transliterated_text` on `FfiSyllable` and `FfiLyricsLine`.

### Gaps
1. Most lyrics providers (LRCLIB, NetEase, SpicyLyrics, or AMLL without `x-roman`) do not supply `transliterated_text`.
2. `SyllableProgress` ([clock.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/sync/clock.rs)) and `FfiSyllableProgress` ([lib.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-ffi/src/lib.rs)) do not forward `transliterated_text` during live playback sync.
3. Neither **Desktop**, **Android**, nor **CLI** renders `transliterated_text` or exposes a romanization display setting.

---

## Phase 1: Core Romanization Engine (`luckymatch-core`)

1. **Create `crates/luckymatch-core/src/lyrics/romanize.rs`** (and export it in [mod.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lyrics/mod.rs)):
   - **Script Detection**: Inspect each line to detect:
     - **Korean**: Hangul syllables / Jamo (`\u{AC00}..=\u{D7AF}`, `\u{1100}..=\u{11FF}`, `\u{3130}..=\u{318F}`).
     - **Japanese**: Hiragana / Katakana (`\u{3040}..=\u{30FF}`), or Kanji mixed with Kana.
     - **Chinese** *(optional)*: Hanzi (`\u{4E00}..=\u{9FFF}`) without Kana or Hangul.
     - **Latin / ASCII**: Skip (`None`), leaving English and other Latin-script lyrics untouched.
   - **Korean → Revised Romanization (Pure Rust, zero external dependencies)**:
     - Algorithmic Hangul syllable decomposition (`(code - 0xAC00)` into Initial / Medial / Final Jamo) mapped to Revised Romanization, with common liaison/assimilation rules for natural pronunciation.
   - **Japanese → Hepburn Romaji (Pure Rust)**:
     - **Kana** (Hiragana / Katakana) → Hepburn Romaji algorithmically (handling `っ`/`ッ` gemination, `ゃ`/`ゅ`/`ょ` digraphs, `ん`, and long vowels `ー`).
     - **Kanji**: Use a pure-Rust morphological tokenizer with an embedded dictionary (such as `lindera` with `ipadic` in [crates/luckymatch-core/Cargo.toml](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/Cargo.toml)) so Kanji compounds are segmented into words and converted to Kana → Romaji accurately.
     - *Trade-off*: `lindera` + `ipadic` works 100% offline on both Windows and Android without C/OpenSSL dependencies, at the cost of ~10–15 MB added binary/APK size.
   - **Chinese → Pinyin *(optional)***:
     - Pure-Rust `pinyin` crate for Hanzi-only lines.

2. **Populate `LyricsDocument`**:
   - Add `populate_romanization(doc: &mut LyricsDocument)`:
     - Preserve existing `transliterated_text` when the provider already supplied it (e.g. AMLL `x-roman`).
     - For `Line` / `Static` lyrics: populate `line.transliterated_text`.
     - For `Syllable` lyrics: romanize the full line for word-boundary context (important for Japanese Kanji compounds) and populate both `syllable.transliterated_text` (for `lead` and `background` tracks) and `line.transliterated_text`.
   - Run `populate_romanization` once when lyrics are fetched/parsed in [waterfall.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lyrics/waterfall.rs) (or lazily on first access) and persist it via [cache.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/lyrics/cache.rs) so rendering never re-runs tokenization at 60 FPS.

3. **Forward `transliterated_text` through live sync**:
   - In [clock.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-core/src/sync/clock.rs), add `pub transliterated_text: Option<String>` to `SyllableProgress` and populate it in `evaluate_lyrics()`.

---

## Phase 2: FFI Contract (`luckymatch-ffi`)

1. In [crates/luckymatch-ffi/src/lib.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-ffi/src/lib.rs), add `pub transliterated_text: Option<String>` to `FfiSyllableProgress` and map it from `SyllableProgress`.
2. Regenerate Kotlin UniFFI bindings (`luckymatch_ffi.kt`) and Android `.so` libraries via [scripts/build-android-rust.ps1](file:///d:/Lucky/Coding/LuckyMatch/scripts/build-android-rust.ps1).

---

## Phase 3: UI & Settings (Desktop, Android, CLI)

Define a shared **Romanization Display Mode** setting across platforms:
- `Off` — Original lyrics only.
- `Subtitles` *(Recommended default)* — Original lyrics with smaller romanized text directly below each line.
- `Replace` — Show romanized text in place of original lyrics (especially useful in compact Overlay mode).

1. **Desktop (`crates/luckymatch-desktop`)**:
   - [settings.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-desktop/src/settings.rs): Add `romanization_mode: RomanizationMode` (`Off | Subtitles | Replace`) to `DesktopSettings`.
   - [settings_view.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-desktop/src/settings_view.rs): Add a selector for Romanization Mode under **Overlay & Appearance** (and optionally a quick toggle in the header/titlebar).
   - [app_view.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-desktop/src/app_view.rs): Update `render_lyrics_stage()` and `render_syllable_line()` to:
     - In `Subtitles` mode: render the romanized line/syllables beneath the active and surrounding lines at a smaller font size and softer alpha.
     - In `Replace` mode: substitute `transliterated_text` (falling back to `text` when `None`) in `render_syllable_line()` and inactive lines.

2. **Android (`android/`)**:
   - [SettingsStore.kt](file:///d:/Lucky/Coding/LuckyMatch/android/app/src/main/java/com/luckymatch/app/data/SettingsStore.kt): Add `romanizationMode: RomanizationMode` to `AppSettings` and persist it in `SharedPreferences`.
   - [SettingsScreen.kt](file:///d:/Lucky/Coding/LuckyMatch/android/app/src/main/java/com/luckymatch/app/ui/SettingsScreen.kt): Add the Romanization Mode selector under **Appearance & Lyrics**.
   - [LyricsComposables.kt](file:///d:/Lucky/Coding/LuckyMatch/android/app/src/main/java/com/luckymatch/app/ui/LyricsComposables.kt) & [KaraokeScreen.kt](file:///d:/Lucky/Coding/LuckyMatch/android/app/src/main/java/com/luckymatch/app/ui/KaraokeScreen.kt):
     - Update `expandForWrapping()` and `LyricsStage()` to support `Off`, `Subtitles`, and `Replace` modes using `FfiSyllableProgress.transliteratedText` and `FfiLyricsLine.transliteratedText`.

3. **CLI (`crates/luckymatch-cli`)** *(optional)*:
   - In [karaoke.rs](file:///d:/Lucky/Coding/LuckyMatch/crates/luckymatch-cli/src/karaoke.rs), add a keybind (e.g. `t`) to toggle romanized display in the terminal view.

---

## Verification Plan

- **Unit tests in `luckymatch-core`**:
  - Korean Hangul → Revised Romanization (basic syllables + common batchim/liaison cases).
  - Japanese Hiragana/Katakana + Kanji → Hepburn Romaji.
  - English/Latin lines remain `None`; existing AMLL `x-roman` values are preserved.
  - `SyllableProgress` carries `transliterated_text`.
- **Cross-platform build checks**:
  - `cargo test -p luckymatch-core` and `cargo check --workspace`
  - Android Rust cross-compile + Gradle build (`scripts/build-android-rust.ps1` + `./gradlew assembleDebug`) to verify the dictionary/crate compiles cleanly for `aarch64-linux-android`.
