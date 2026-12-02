use std::borrow::Cow;
use std::sync::OnceLock;

use lindera_segmenter::dictionary::load_dictionary;
use lindera_segmenter::mode::Mode;
use lindera_segmenter::segmenter::Segmenter;
use pinyin::ToPinyin;

use crate::lyrics::model::{LyricsDocument, Syllable};

static JAPANESE_SEGMENTER: OnceLock<Option<Segmenter>> = OnceLock::new();

fn japanese_segmenter() -> Option<&'static Segmenter> {
    JAPANESE_SEGMENTER
        .get_or_init(|| {
            let dict = load_dictionary("embedded://ipadic").ok()?;
            Some(Segmenter::new(Mode::Normal, dict, None))
        })
        .as_ref()
}

#[inline]
pub fn is_hangul_syllable(c: char) -> bool {
    matches!(c, '\u{AC00}'..='\u{D7A3}')
}

#[inline]
pub fn is_hangul(c: char) -> bool {
    is_hangul_syllable(c) || matches!(c, '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}')
}

#[inline]
pub fn is_kana(c: char) -> bool {
    matches!(
        c,
        '\u{3040}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}'
    )
}

#[inline]
pub fn is_han(c: char) -> bool {
    matches!(
        c,
        '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '\u{F900}'..='\u{FAFF}'
    )
}

#[inline]
fn has_cjk_or_hangul(s: &str) -> bool {
    s.chars().any(|c| is_hangul(c) || is_kana(c) || is_han(c))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineScript {
    Japanese,
    Korean,
    Chinese,
}

fn detect_line_script(text: &str, doc_has_kana: bool) -> Option<LineScript> {
    let mut saw_hangul = false;
    let mut saw_kana = false;
    let mut saw_han = false;
    for ch in text.chars() {
        if is_hangul(ch) {
            saw_hangul = true;
        } else if is_kana(ch) {
            saw_kana = true;
        } else if is_han(ch) {
            saw_han = true;
        }
    }
    if saw_kana || (doc_has_kana && saw_han && !saw_hangul) {
        Some(LineScript::Japanese)
    } else if saw_hangul {
        Some(LineScript::Korean)
    } else if saw_han {
        Some(LineScript::Chinese)
    } else {
        None
    }
}

/// Romanize a single lyrics line based on its detected script (Japanese Romaji, Korean Revised
/// Romanization, or Chinese Pinyin). Returns `None` for Latin/ASCII-only lines.
pub fn romanize_line(text: &str, doc_has_kana: bool) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || !has_cjk_or_hangul(trimmed) {
        return None;
    }

    let script = detect_line_script(trimmed, doc_has_kana)?;
    let out = match script {
        LineScript::Japanese => {
            if trimmed.chars().any(is_hangul) {
                romanize_mixed_hangul_and_cjk(trimmed, true)
            } else {
                romanize_japanese_line(trimmed)
            }
        }
        LineScript::Korean => romanize_korean_line(trimmed),
        LineScript::Chinese => romanize_chinese_line(trimmed),
    };

    let normalized = clean_joined_spacing(&out);
    if normalized.is_empty() || normalized == trimmed {
        None
    } else {
        Some(normalized)
    }
}

/// Populate `transliterated_text` on all lines and syllables in `doc` that lack an existing
/// provider transliteration (such as AMLL `x-roman`).
pub fn populate_romanization(doc: &mut LyricsDocument) {
    if doc.lines.is_empty() {
        return;
    }
    let doc_has_kana = doc.lines.iter().any(|l| l.text.chars().any(is_kana));

    for line in &mut doc.lines {
        let has_line_tr = line
            .transliterated_text
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        if !has_line_tr {
            line.transliterated_text = romanize_line(&line.text, doc_has_kana);
        }

        populate_track_romanization(&mut line.lead.syllables, doc_has_kana);
        for bg in &mut line.background {
            populate_track_romanization(&mut bg.syllables, doc_has_kana);
        }
    }
}

fn populate_track_romanization(syllables: &mut [Syllable], doc_has_kana: bool) {
    if syllables.is_empty()
        || syllables
            .iter()
            .any(|s| s.transliterated_text.as_deref().is_some_and(|t| !t.trim().is_empty()))
    {
        return;
    }

    if syllables.len() == 1 {
        syllables[0].transliterated_text = romanize_line(&syllables[0].text, doc_has_kana);
        return;
    }

    // Build concatenated text and track each syllable's byte span in it so word-level
    // morphological analysis (Japanese) and cross-syllable liaison (Korean) see full context.
    let mut joined = String::new();
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(syllables.len());
    for (i, syl) in syllables.iter().enumerate() {
        let start = joined.len();
        joined.push_str(&syl.text);
        let end = joined.len();
        spans.push((start, end));
        if i + 1 < syllables.len() && !syl.is_part_of_word {
            joined.push(' ');
        }
    }

    if !has_cjk_or_hangul(&joined) {
        return;
    }

    let Some(script) = detect_line_script(&joined, doc_has_kana) else {
        return;
    };

    match script {
        LineScript::Korean => {
            if joined.chars().any(is_kana) {
                for syl in syllables.iter_mut() {
                    syl.transliterated_text = romanize_line(&syl.text, doc_has_kana);
                }
            } else {
                romanize_korean_syllables(&joined, &spans, syllables);
            }
        }
        LineScript::Japanese => {
            if joined.chars().any(is_hangul) {
                for syl in syllables.iter_mut() {
                    syl.transliterated_text = romanize_line(&syl.text, doc_has_kana);
                }
            } else {
                romanize_japanese_syllables(&joined, &spans, syllables);
            }
        }
        LineScript::Chinese => {
            romanize_chinese_syllables(syllables);
        }
    }
}

fn romanize_mixed_hangul_and_cjk(text: &str, prefer_japanese: bool) -> String {
    let mut out = String::new();
    let mut buf = String::new();
    let mut buf_is_hangul: Option<bool> = None;

    let flush = |buf: &mut String, is_hangul: bool, out: &mut String| {
        if buf.is_empty() {
            return;
        }
        let piece = if is_hangul {
            romanize_korean_line(buf)
        } else if prefer_japanese {
            romanize_japanese_line(buf)
        } else {
            romanize_chinese_line(buf)
        };
        if !out.is_empty()
            && !out.ends_with(' ')
            && !piece.starts_with(' ')
            && !piece.chars().next().is_some_and(is_closing_punct)
        {
            out.push(' ');
        }
        out.push_str(&piece);
        buf.clear();
    };

    for ch in text.chars() {
        let ch_hangul = is_hangul_syllable(ch);
        match buf_is_hangul {
            Some(prev) if prev == ch_hangul || (!ch_hangul && ch.is_ascii_whitespace()) => {
                buf.push(ch);
            }
            Some(prev) => {
                flush(&mut buf, prev, &mut out);
                buf.push(ch);
                buf_is_hangul = Some(ch_hangul);
            }
            None => {
                buf.push(ch);
                buf_is_hangul = Some(ch_hangul);
            }
        }
    }
    if let Some(prev) = buf_is_hangul {
        flush(&mut buf, prev, &mut out);
    }
    out
}

// ---------------------------------------------------------------------------
// Japanese -> Modified Hepburn Romaji
// ---------------------------------------------------------------------------

struct JaTokenPiece {
    byte_start: usize,
    byte_end: usize,
    romaji: String,
    is_punct: bool,
    attach_next: bool,
}

fn tokenize_japanese(text: &str) -> Vec<JaTokenPiece> {
    if let Some(seg) = japanese_segmenter() {
        if let Ok(mut tokens) = seg.segment(Cow::Borrowed(text)) {
            struct RawTok {
                byte_start: usize,
                byte_end: usize,
                surface: String,
                katakana_reading: Option<String>,
            }

            let mut raw_tokens = Vec::with_capacity(tokens.len());
            for tok in tokens.iter_mut() {
                let surface = tok.surface.as_ref().to_string();
                let byte_start = tok.byte_start;
                let byte_end = tok.byte_end;
                let details = tok.details();

                let is_particle = details.first().copied() == Some("助詞");
                let reading = if is_particle {
                    details
                        .get(8)
                        .copied()
                        .filter(|s| !s.is_empty() && *s != "*")
                        .or_else(|| details.get(7).copied().filter(|s| !s.is_empty() && *s != "*"))
                } else {
                    details
                        .get(7)
                        .copied()
                        .filter(|s| !s.is_empty() && *s != "*")
                };

                let katakana_reading = if surface.chars().all(|c| !is_kana(c) && !is_han(c)) {
                    None
                } else {
                    Some(
                        reading
                            .unwrap_or(&surface)
                            .chars()
                            .map(to_katakana_char)
                            .collect(),
                    )
                };

                raw_tokens.push(RawTok {
                    byte_start,
                    byte_end,
                    surface,
                    katakana_reading,
                });
            }

            let mut out = Vec::with_capacity(raw_tokens.len());
            for i in 0..raw_tokens.len() {
                let tok = &raw_tokens[i];
                let mut attach_next = false;
                let romaji = match &tok.katakana_reading {
                    None => normalize_jp_punct(&tok.surface),
                    Some(kata) => {
                        let mut converted = kana_to_romaji(kata);
                        // If a token ends with small tsu `ッ` (e.g. `待っ` + `てる`),
                        // geminate into the following token's initial consonant and keep them joined.
                        if kata.ends_with('ッ') {
                            if let Some(next_kata) = raw_tokens
                                .get(i + 1)
                                .and_then(|nt| nt.katakana_reading.as_deref())
                            {
                                let next_rom = kana_to_romaji(next_kata);
                                if next_rom.starts_with("ch") {
                                    converted.push('t');
                                    attach_next = true;
                                } else if let Some(first) = next_rom.chars().next() {
                                    if first.is_ascii_alphabetic() && !is_ascii_vowel(first) {
                                        converted.push(first);
                                        attach_next = true;
                                    }
                                }
                            }
                        }
                        normalize_jp_punct(&converted)
                    }
                };

                let trimmed = romaji.trim();
                let is_punct = !trimmed.is_empty()
                    && trimmed
                        .chars()
                        .all(|c| c.is_ascii_punctuation() || is_jp_punct(c));
                out.push(JaTokenPiece {
                    byte_start: tok.byte_start,
                    byte_end: tok.byte_end,
                    romaji,
                    is_punct,
                    attach_next,
                });
            }
            return out;
        }
    }

    vec![JaTokenPiece {
        byte_start: 0,
        byte_end: text.len(),
        romaji: normalize_jp_punct(&kana_to_romaji(text)),
        is_punct: false,
        attach_next: false,
    }]
}

fn romanize_japanese_line(text: &str) -> String {
    let tokens = tokenize_japanese(text);
    let mut out = String::new();
    let mut skip_next_space = false;
    for tok in tokens {
        let piece = tok.romaji.trim();
        if piece.is_empty() {
            continue;
        }
        append_romaji_token(&mut out, piece, skip_next_space);
        skip_next_space = tok.attach_next;
    }
    clean_joined_spacing(&out)
}

fn append_romaji_token(out: &mut String, piece: &str, force_attach: bool) {
    if piece.is_empty() {
        return;
    }
    if out.is_empty() {
        out.push_str(piece);
        return;
    }
    let prev_char = out.chars().last();
    let next_char = piece.chars().next();
    let no_space = force_attach
        || prev_char.is_some_and(|c| c.is_whitespace() || is_opening_punct(c))
        || next_char.is_some_and(is_closing_punct);
    if !no_space {
        out.push(' ');
    }
    out.push_str(piece);
}

fn romanize_japanese_syllables(joined: &str, spans: &[(usize, usize)], syllables: &mut [Syllable]) {
    let tokens = tokenize_japanese(joined);
    let mut per_syl: Vec<String> = vec![String::new(); syllables.len()];
    let mut token_ends_on_syl: Vec<bool> = vec![false; syllables.len()];
    let mut skip_next_space = false;

    for tok in &tokens {
        let rom_trimmed = tok.romaji.trim();
        if rom_trimmed.is_empty() {
            continue;
        }

        let overlapping: Vec<usize> = spans
            .iter()
            .enumerate()
            .filter_map(|(idx, &(s, e))| (s < tok.byte_end && e > tok.byte_start).then_some(idx))
            .collect();

        if overlapping.is_empty() {
            continue;
        }

        if overlapping.len() == 1 {
            let idx = overlapping[0];
            append_romaji_token(&mut per_syl[idx], rom_trimmed, skip_next_space);
            if spans[idx].1 <= tok.byte_end && !tok.is_punct && !tok.attach_next {
                token_ends_on_syl[idx] = true;
            }
            skip_next_space = tok.attach_next;
            continue;
        }

        // Token spans multiple syllables (e.g., `駆` + `け` + `る` for `駆ける`).
        let parts = distribute_token_across_syllables(
            rom_trimmed,
            &overlapping
                .iter()
                .map(|&idx| syllables[idx].text.as_str())
                .collect::<Vec<_>>(),
        );
        for (pos, (&idx, part)) in overlapping.iter().zip(parts.into_iter()).enumerate() {
            if !part.is_empty() {
                append_romaji_token(&mut per_syl[idx], &part, pos == 0 && skip_next_space);
            }
        }
        if let Some(&last_idx) = overlapping.last() {
            if spans[last_idx].1 <= tok.byte_end && !tok.is_punct && !tok.attach_next {
                token_ends_on_syl[last_idx] = true;
            }
        }
        skip_next_space = tok.attach_next;
    }

    for i in 0..syllables.len() {
        let mut text = clean_joined_spacing(&per_syl[i]);
        if text.is_empty() {
            text = normalize_jp_punct(&syllables[i].text);
        }
        // Mark word boundaries between Japanese syllables that have no space in the original
        // script (`is_part_of_word == true`), unless the next syllable starts with closing punct.
        if token_ends_on_syl[i] && syllables[i].is_part_of_word && i + 1 < syllables.len() {
            let next_starts_closing = per_syl[i + 1]
                .trim_start()
                .chars()
                .next()
                .or_else(|| syllables[i + 1].text.trim_start().chars().next())
                .is_some_and(is_closing_punct);
            if !next_starts_closing && !text.ends_with(' ') {
                text.push(' ');
            }
        }
        syllables[i].transliterated_text = if text.is_empty() { None } else { Some(text) };
    }
}

fn distribute_token_across_syllables(token_romaji: &str, syl_texts: &[&str]) -> Vec<String> {
    let n = syl_texts.len();
    let mut out = vec![String::new(); n];
    if n == 0 {
        return out;
    }
    if n == 1 {
        out[0] = token_romaji.to_string();
        return out;
    }

    let mut rem = token_romaji;
    let mut left = 0usize;
    let mut right = n;

    // Anchor pure-kana prefix syllables from the left.
    while left < right && is_pure_kana(syl_texts[left]) {
        let kana_rom = kana_to_romaji(syl_texts[left]);
        if !kana_rom.is_empty() && rem.starts_with(&kana_rom) {
            out[left] = kana_rom.clone();
            rem = &rem[kana_rom.len()..];
            left += 1;
        } else {
            break;
        }
    }

    // Anchor pure-kana suffix syllables from the right.
    while right > left && is_pure_kana(syl_texts[right - 1]) {
        let kana_rom = kana_to_romaji(syl_texts[right - 1]);
        if !kana_rom.is_empty() && rem.ends_with(&kana_rom) {
            out[right - 1] = kana_rom.clone();
            rem = &rem[..rem.len() - kana_rom.len()];
            right -= 1;
        } else {
            break;
        }
    }

    if left >= right {
        if !rem.is_empty() {
            if left > 0 {
                out[left - 1].push_str(rem);
            } else if right < n {
                out[right] = format!("{rem}{}", out[right]);
            }
        }
        return out;
    }

    // Distribute remaining romaji across [left..right] proportionally by char length.
    let rem_chars: Vec<char> = rem.chars().collect();
    if right - left == 1 {
        out[left] = rem.to_string();
        return out;
    }

    let weights: Vec<usize> = (left..right)
        .map(|i| syl_texts[i].chars().count().max(1))
        .collect();
    let total_w: usize = weights.iter().sum::<usize>().max(1);
    let mut cursor = 0usize;
    let mut acc_w = 0usize;
    for (offset, w) in weights.iter().enumerate() {
        let idx = left + offset;
        acc_w += *w;
        let next_cursor = if idx + 1 == right {
            rem_chars.len()
        } else {
            ((rem_chars.len() * acc_w) / total_w).clamp(cursor, rem_chars.len())
        };
        out[idx] = rem_chars[cursor..next_cursor].iter().collect();
        cursor = next_cursor;
    }

    out
}

fn is_pure_kana(s: &str) -> bool {
    let trimmed = s.trim();
    !trimmed.is_empty() && trimmed.chars().all(is_kana)
}

#[inline]
fn to_katakana_char(c: char) -> char {
    match c {
        '\u{3041}'..='\u{3096}' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
        '\u{309D}' => '\u{30FD}',
        '\u{309E}' => '\u{30FE}',
        _ => c,
    }
}

pub(crate) fn kana_to_romaji(input: &str) -> String {
    let chars: Vec<char> = input.chars().map(to_katakana_char).collect();
    let mut out = String::with_capacity(chars.len() * 2);
    let mut i = 0usize;

    while i < chars.len() {
        let c = chars[i];

        // Small tsu (gemination)
        if c == 'ッ' {
            if let Some((next_rom, _)) = match_kana_at(&chars, i + 1) {
                if next_rom.starts_with("ch") {
                    out.push('t');
                } else if let Some(first) = next_rom.chars().next() {
                    if first.is_ascii_alphabetic() && !is_ascii_vowel(first) {
                        out.push(first);
                    }
                }
            }
            i += 1;
            continue;
        }

        // Syllabic N
        if c == 'ン' {
            let needs_apostrophe = match_kana_at(&chars, i + 1)
                .and_then(|(next_rom, _)| next_rom.chars().next())
                .is_some_and(|ch| is_ascii_vowel(ch) || ch == 'y');
            out.push('n');
            if needs_apostrophe {
                out.push('\'');
            }
            i += 1;
            continue;
        }

        // Prolonged sound mark
        if c == 'ー' {
            if let Some(last_vowel) = out.chars().rev().find(|ch| ch.is_ascii_alphabetic()) {
                if is_ascii_vowel(last_vowel) {
                    out.push(last_vowel);
                }
            }
            i += 1;
            continue;
        }

        if let Some((rom, consumed)) = match_kana_at(&chars, i) {
            out.push_str(rom);
            i += consumed;
        } else {
            out.push(c);
            i += 1;
        }
    }

    out
}

#[inline]
fn is_ascii_vowel(c: char) -> bool {
    matches!(c.to_ascii_lowercase(), 'a' | 'i' | 'u' | 'e' | 'o')
}

fn match_kana_at(chars: &[char], idx: usize) -> Option<(&'static str, usize)> {
    if idx >= chars.len() {
        return None;
    }
    if idx + 1 < chars.len() {
        let pair = (chars[idx], chars[idx + 1]);
        if let Some(rom) = match_katakana_digraph(pair.0, pair.1) {
            return Some((rom, 2));
        }
    }
    match_katakana_single(chars[idx]).map(|rom| (rom, 1))
}

fn match_katakana_digraph(a: char, b: char) -> Option<&'static str> {
    Some(match (a, b) {
        ('キ', 'ャ') => "kya",
        ('キ', 'ュ') => "kyu",
        ('キ', 'ョ') => "kyo",
        ('シ', 'ャ') => "sha",
        ('シ', 'ュ') => "shu",
        ('シ', 'ェ') => "she",
        ('シ', 'ョ') => "sho",
        ('チ', 'ャ') => "cha",
        ('チ', 'ュ') => "chu",
        ('チ', 'ェ') => "che",
        ('チ', 'ョ') => "cho",
        ('ニ', 'ャ') => "nya",
        ('ニ', 'ュ') => "nyu",
        ('ニ', 'ョ') => "nyo",
        ('ヒ', 'ャ') => "hya",
        ('ヒ', 'ュ') => "hyu",
        ('ヒ', 'ョ') => "hyo",
        ('ミ', 'ャ') => "mya",
        ('ミ', 'ュ') => "myu",
        ('ミ', 'ョ') => "myo",
        ('リ', 'ャ') => "rya",
        ('リ', 'ュ') => "ryu",
        ('リ', 'ョ') => "ryo",
        ('ギ', 'ャ') => "gya",
        ('ギ', 'ュ') => "gyu",
        ('ギ', 'ョ') => "gyo",
        ('ジ', 'ャ') => "ja",
        ('ジ', 'ュ') => "ju",
        ('ジ', 'ェ') => "je",
        ('ジ', 'ョ') => "jo",
        ('ヂ', 'ャ') => "ja",
        ('ヂ', 'ュ') => "ju",
        ('ヂ', 'ョ') => "jo",
        ('ビ', 'ャ') => "bya",
        ('ビ', 'ュ') => "byu",
        ('ビ', 'ョ') => "byo",
        ('ピ', 'ャ') => "pya",
        ('ピ', 'ュ') => "pyu",
        ('ピ', 'ョ') => "pyo",
        // Loanword / extended katakana digraphs
        ('テ', 'ィ') => "ti",
        ('テ', 'ュ') => "tyu",
        ('デ', 'ィ') => "di",
        ('デ', 'ュ') => "dyu",
        ('ト', 'ゥ') => "tu",
        ('ド', 'ゥ') => "du",
        ('フ', 'ァ') => "fa",
        ('フ', 'ィ') => "fi",
        ('フ', 'ェ') => "fe",
        ('フ', 'ォ') => "fo",
        ('フ', 'ュ') => "fyu",
        ('ヴ', 'ァ') => "va",
        ('ヴ', 'ィ') => "vi",
        ('ヴ', 'ェ') => "ve",
        ('ヴ', 'ォ') => "vo",
        ('ウ', 'ィ') => "wi",
        ('ウ', 'ェ') => "we",
        ('ウ', 'ォ') => "wo",
        ('ツ', 'ァ') => "tsa",
        ('ツ', 'ィ') => "tsi",
        ('ツ', 'ェ') => "tse",
        ('ツ', 'ォ') => "tso",
        _ => return None,
    })
}

fn match_katakana_single(c: char) -> Option<&'static str> {
    Some(match c {
        'ア' | 'ァ' => "a",
        'イ' | 'ィ' => "i",
        'ウ' | 'ゥ' => "u",
        'エ' | 'ェ' => "e",
        'オ' | 'ォ' => "o",
        'カ' | 'ヵ' => "ka",
        'キ' => "ki",
        'ク' => "ku",
        'ケ' | 'ヶ' => "ke",
        'コ' => "ko",
        'サ' => "sa",
        'シ' => "shi",
        'ス' => "su",
        'セ' => "se",
        'ソ' => "so",
        'タ' => "ta",
        'チ' => "chi",
        'ツ' => "tsu",
        'テ' => "te",
        'ト' => "to",
        'ナ' => "na",
        'ニ' => "ni",
        'ヌ' => "nu",
        'ネ' => "ne",
        'ノ' => "no",
        'ハ' => "ha",
        'ヒ' => "hi",
        'フ' => "fu",
        'ヘ' => "he",
        'ホ' => "ho",
        'マ' => "ma",
        'ミ' => "mi",
        'ム' => "mu",
        'メ' => "me",
        'モ' => "mo",
        'ヤ' | 'ャ' => "ya",
        'ユ' | 'ュ' => "yu",
        'ヨ' | 'ョ' => "yo",
        'ラ' => "ra",
        'リ' => "ri",
        'ル' => "ru",
        'レ' => "re",
        'ロ' => "ro",
        'ワ' | 'ヮ' => "wa",
        'ヰ' => "wi",
        'ヱ' => "we",
        'ヲ' => "o",
        'ガ' => "ga",
        'ギ' => "gi",
        'グ' => "gu",
        'ゲ' => "ge",
        'ゴ' => "go",
        'ザ' => "za",
        'ジ' => "ji",
        'ズ' => "zu",
        'ゼ' => "ze",
        'ゾ' => "zo",
        'ダ' => "da",
        'ヂ' => "ji",
        'ヅ' => "zu",
        'デ' => "de",
        'ド' => "do",
        'バ' => "ba",
        'ビ' => "bi",
        'ブ' => "bu",
        'ベ' => "be",
        'ボ' => "bo",
        'パ' => "pa",
        'ピ' => "pi",
        'プ' => "pu",
        'ペ' => "pe",
        'ポ' => "po",
        'ヴ' => "vu",
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Korean Hangul -> Revised Romanization (pure Rust, zero dependencies)
// ---------------------------------------------------------------------------

const KO_INITIALS: [&str; 19] = [
    "g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p",
    "h",
];

const KO_MEDIALS: [&str; 21] = [
    "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we",
    "wi", "yu", "eu", "ui", "i",
];

const KO_FINALS: [&str; 28] = [
    "", "k", "k", "k", "n", "n", "n", "t", "l", "k", "m", "l", "l", "l", "p", "l", "m", "p", "p",
    "t", "t", "ng", "t", "t", "k", "t", "p", "t",
];

#[inline]
fn decompose_hangul(c: char) -> (usize, usize, usize) {
    let s = (c as u32 - 0xAC00) as usize;
    let lead = s / 588;
    let vowel = (s % 588) / 28;
    let tail = s % 28;
    (lead, vowel, tail)
}

#[inline]
fn is_y_or_i_vowel(vowel: usize) -> bool {
    // ya(2), yae(3), yeo(6), ye(7), yo(12), yu(17), i(20)
    matches!(vowel, 2 | 3 | 6 | 7 | 12 | 17 | 20)
}

pub(crate) fn romanize_korean_run(chars: &[char]) -> Vec<String> {
    if chars.is_empty() {
        return Vec::new();
    }

    let mut decomposed: Vec<(usize, usize, usize)> =
        chars.iter().copied().map(decompose_hangul).collect();
    let mut leads: Vec<&'static str> = decomposed.iter().map(|&(l, _, _)| KO_INITIALS[l]).collect();
    let mut tails: Vec<&'static str> = decomposed.iter().map(|&(_, _, t)| KO_FINALS[t]).collect();

    for i in 0..decomposed.len().saturating_sub(1) {
        let (_, _, prev_tail) = decomposed[i];
        let (next_lead, next_vowel, _) = decomposed[i + 1];

        if prev_tail == 0 {
            continue;
        }

        // 1. Liaison before null initial `ㅇ` (11)
        if next_lead == 11 {
            match prev_tail {
                1 => {
                    tails[i] = "";
                    leads[i + 1] = "g";
                }
                2 => {
                    tails[i] = "";
                    leads[i + 1] = "kk";
                }
                3 => {
                    // ㄳ -> k + s
                    tails[i] = "k";
                    leads[i + 1] = "s";
                }
                4 => {
                    tails[i] = "";
                    leads[i + 1] = "n";
                }
                5 => {
                    // ㄵ -> n + j
                    tails[i] = "n";
                    leads[i + 1] = "j";
                }
                6 => {
                    // ㄶ -> n + silent h
                    tails[i] = "n";
                    leads[i + 1] = "";
                }
                7 => {
                    tails[i] = "";
                    leads[i + 1] = if is_y_or_i_vowel(next_vowel) { "j" } else { "d" };
                }
                8 => {
                    tails[i] = "";
                    leads[i + 1] = "r";
                }
                9 => {
                    // ㄺ -> l + g
                    tails[i] = "l";
                    leads[i + 1] = "g";
                }
                10 => {
                    // ㄻ -> l + m
                    tails[i] = "l";
                    leads[i + 1] = "m";
                }
                11 => {
                    // ㄼ -> l + b
                    tails[i] = "l";
                    leads[i + 1] = "b";
                }
                12 => {
                    // ㄽ -> l + s
                    tails[i] = "l";
                    leads[i + 1] = "s";
                }
                13 => {
                    // ㄾ -> l + t/ch
                    tails[i] = "l";
                    leads[i + 1] = if is_y_or_i_vowel(next_vowel) { "ch" } else { "t" };
                }
                14 => {
                    // ㄿ -> l + p
                    tails[i] = "l";
                    leads[i + 1] = "p";
                }
                15 => {
                    // ㅀ -> l + silent h
                    tails[i] = "l";
                    leads[i + 1] = "";
                }
                16 => {
                    tails[i] = "";
                    leads[i + 1] = "m";
                }
                17 => {
                    tails[i] = "";
                    leads[i + 1] = "b";
                }
                18 => {
                    // ㅄ -> p + s
                    tails[i] = "p";
                    leads[i + 1] = "s";
                }
                19 => {
                    tails[i] = "";
                    leads[i + 1] = "s";
                }
                20 => {
                    tails[i] = "";
                    leads[i + 1] = "ss";
                }
                21 => {
                    // ㅇ stays ng
                    tails[i] = "ng";
                    leads[i + 1] = "";
                }
                22 => {
                    tails[i] = "";
                    leads[i + 1] = "j";
                }
                23 => {
                    tails[i] = "";
                    leads[i + 1] = "ch";
                }
                24 => {
                    tails[i] = "";
                    leads[i + 1] = "k";
                }
                25 => {
                    tails[i] = "";
                    leads[i + 1] = if is_y_or_i_vowel(next_vowel) { "ch" } else { "t" };
                }
                26 => {
                    tails[i] = "";
                    leads[i + 1] = "p";
                }
                27 => {
                    // ㅎ is silent before vowel
                    tails[i] = "";
                    leads[i + 1] = "";
                }
                _ => {}
            }
            continue;
        }

        // 2. Aspiration: ㅎ/ㄶ/ㅀ + ㄱ/ㄷ/ㅈ -> drops h + k/t/ch
        if matches!(prev_tail, 6 | 15 | 27) && matches!(next_lead, 0 | 3 | 12) {
            tails[i] = match prev_tail {
                6 => "n",
                15 => "l",
                _ => "",
            };
            leads[i + 1] = match next_lead {
                0 => "k",
                3 => "t",
                12 => "ch",
                _ => leads[i + 1],
            };
            continue;
        }

        // Aspiration: ㄱ/ㄷ/ㅂ/ㅈ (or ㄺ/ㄼ) + ㅎ(18) -> k/t/p/ch
        if next_lead == 18 && matches!(prev_tail, 1 | 2 | 7 | 9 | 11 | 17 | 22) {
            tails[i] = match prev_tail {
                9 | 11 => "l",
                _ => "",
            };
            leads[i + 1] = match prev_tail {
                1 | 2 | 9 => "k",
                7 => "t",
                11 | 17 => "p",
                22 => "ch",
                _ => leads[i + 1],
            };
            continue;
        }

        // 3. Nasalization before ㄴ(2) or ㅁ(6)
        if matches!(next_lead, 2 | 6) {
            match prev_tail {
                1 | 2 | 3 | 9 | 24 => tails[i] = "ng",
                7 | 19 | 20 | 22 | 23 | 25 | 27 => tails[i] = "n",
                14 | 17 | 18 | 26 => tails[i] = "m",
                _ => {}
            }
        }

        // 4. Liquidization: ㄴ(4) + ㄹ(5) or ㄹ(8/15) + ㄴ(2) or ㄹ(8) + ㄹ(5) -> l + l
        if (prev_tail == 4 && next_lead == 5)
            || (matches!(prev_tail, 8 | 15) && next_lead == 2)
            || (prev_tail == 8 && next_lead == 5)
        {
            tails[i] = "l";
            leads[i + 1] = "l";
        }
    }

    // `decomposed` is no longer mutated, avoid unused mut lint cleanly.
    let _ = &mut decomposed;

    decomposed
        .into_iter()
        .enumerate()
        .map(|(i, (_, vowel, _))| format!("{}{}{}", leads[i], KO_MEDIALS[vowel], tails[i]))
        .collect()
}

fn romanize_korean_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    let mut run: Vec<char> = Vec::new();

    let flush_run = |run: &mut Vec<char>, out: &mut String| {
        if run.is_empty() {
            return;
        }
        for piece in romanize_korean_run(run) {
            out.push_str(&piece);
        }
        run.clear();
    };

    for ch in text.chars() {
        if is_hangul_syllable(ch) {
            run.push(ch);
        } else {
            flush_run(&mut run, &mut out);
            out.push(ch);
        }
    }
    flush_run(&mut run, &mut out);
    normalize_jp_punct(&out)
}

fn romanize_korean_syllables(joined: &str, spans: &[(usize, usize)], syllables: &mut [Syllable]) {
    // Map every byte offset inside a Hangul syllable char in `joined` to its romanized string.
    let mut byte_to_rom: Vec<Option<String>> = vec![None; joined.len()];
    let mut run_chars: Vec<char> = Vec::new();
    let mut run_starts: Vec<usize> = Vec::new();

    let flush_run = |run_chars: &mut Vec<char>,
                     run_starts: &mut Vec<usize>,
                     byte_to_rom: &mut [Option<String>]| {
        if run_chars.is_empty() {
            return;
        }
        let roms = romanize_korean_run(run_chars);
        for (&byte_pos, rom) in run_starts.iter().zip(roms.into_iter()) {
            byte_to_rom[byte_pos] = Some(rom);
        }
        run_chars.clear();
        run_starts.clear();
    };

    for (idx, ch) in joined.char_indices() {
        if is_hangul_syllable(ch) {
            run_chars.push(ch);
            run_starts.push(idx);
        } else {
            flush_run(&mut run_chars, &mut run_starts, &mut byte_to_rom);
        }
    }
    flush_run(&mut run_chars, &mut run_starts, &mut byte_to_rom);

    for (syl, &(start, end)) in syllables.iter_mut().zip(spans.iter()) {
        if start >= end || end > joined.len() {
            continue;
        }
        let slice = &joined[start..end];
        let mut buf = String::new();
        for (rel_idx, ch) in slice.char_indices() {
            let abs_idx = start + rel_idx;
            if is_hangul_syllable(ch) {
                if let Some(rom) = &byte_to_rom[abs_idx] {
                    buf.push_str(rom);
                }
            } else {
                buf.push(ch);
            }
        }
        let cleaned = normalize_jp_punct(&buf);
        syl.transliterated_text = if cleaned.trim().is_empty() {
            None
        } else {
            Some(cleaned)
        };
    }
}

// ---------------------------------------------------------------------------
// Chinese Hanzi -> Plain Pinyin
// ---------------------------------------------------------------------------

fn romanize_chinese_line(text: &str) -> String {
    let mut out = String::new();
    let mut prev_was_pinyin = false;

    for ch in text.chars() {
        if let Some(py) = ch.to_pinyin() {
            let plain = py.plain();
            if !out.is_empty()
                && !out.ends_with(' ')
                && (prev_was_pinyin
                    || out
                        .chars()
                        .last()
                        .is_some_and(|c| c.is_alphanumeric() && !is_opening_punct(c)))
            {
                out.push(' ');
            }
            out.push_str(plain);
            prev_was_pinyin = true;
        } else {
            let mapped = match ch {
                '，' => ',',
                '。' => '.',
                '！' => '!',
                '？' => '?',
                '　' => ' ',
                _ => ch,
            };
            if prev_was_pinyin && mapped.is_alphanumeric() && !out.ends_with(' ') {
                out.push(' ');
            }
            out.push(mapped);
            prev_was_pinyin = false;
        }
    }

    clean_joined_spacing(&out)
}

fn romanize_chinese_syllables(syllables: &mut [Syllable]) {
    for i in 0..syllables.len() {
        let raw = &syllables[i].text;
        let has_han = raw.chars().any(is_han);
        let mut text = if has_han {
            romanize_chinese_line(raw)
        } else {
            normalize_jp_punct(raw)
        };
        if has_han && syllables[i].is_part_of_word && i + 1 < syllables.len() {
            let next_starts_word = syllables[i + 1]
                .text
                .trim_start()
                .chars()
                .next()
                .is_some_and(|c| is_han(c) || c.is_alphanumeric());
            if next_starts_word && !text.ends_with(' ') {
                text.push(' ');
            }
        }
        syllables[i].transliterated_text = if text.trim().is_empty() {
            None
        } else {
            Some(text)
        };
    }
}

// ---------------------------------------------------------------------------
// Punctuation & spacing helpers
// ---------------------------------------------------------------------------

#[inline]
fn is_jp_punct(c: char) -> bool {
    matches!(
        c,
        '、' | '。' | '！' | '？' | '「' | '」' | '『' | '』' | '（' | '）' | '［' | '］' | '・'
            | '〜' | '～' | '　' | '，'
    )
}

#[inline]
fn is_opening_punct(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '「' | '『' | '（' | '［' | '“' | '‘')
}

#[inline]
fn is_closing_punct(c: char) -> bool {
    matches!(
        c,
        ',' | '.' | '!' | '?' | ')' | ']' | '}' | ':' | ';' | '、' | '。' | '！' | '？'
            | '」' | '』' | '）' | '］' | '，' | '”' | '’' | '\'' | '"'
    )
}

fn normalize_jp_punct(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '、' | '，' => out.push(','),
            '。' => out.push('.'),
            '！' => out.push('!'),
            '？' => out.push('?'),
            '（' => out.push('('),
            '）' => out.push(')'),
            '［' => out.push('['),
            '］' => out.push(']'),
            '「' | '」' | '『' | '』' => out.push('"'),
            '〜' | '～' => out.push('~'),
            '・' | '　' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

fn clean_joined_spacing(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for tok in s.split_whitespace() {
        if out.is_empty() {
            out.push_str(tok);
            continue;
        }
        let prev_open = out.chars().last().is_some_and(is_opening_punct);
        let next_close = tok.chars().next().is_some_and(is_closing_punct);
        if !prev_open && !next_close {
            out.push(' ');
        }
        out.push_str(tok);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::model::{LyricsKind, LyricsLine, VocalTrack};

    #[test]
    fn romanizes_japanese_kana_kanji_and_particles() {
        assert_eq!(
            romanize_line("夜に駆ける", true).as_deref(),
            Some("yoru ni kakeru")
        );
        assert_eq!(
            romanize_line("東京は美しい", true).as_deref(),
            Some("toukyou wa utsukushii")
        );
        assert_eq!(
            romanize_line("学校へ行く", true).as_deref(),
            Some("gakkou e iku")
        );
        assert_eq!(
            romanize_line("夢を見る", true).as_deref(),
            Some("yume o miru")
        );
        assert_eq!(
            romanize_line("ずっと待ってる", true).as_deref(),
            Some("zutto matteru")
        );
        assert_eq!(
            romanize_line("ヒーローマッチ", true).as_deref(),
            Some("hiiroo matchi")
        );
    }

    #[test]
    fn kanji_only_line_in_japanese_song_uses_japanese_reading() {
        let mut doc = LyricsDocument {
            kind: LyricsKind::Line,
            song_writers: vec![],
            lines: vec![
                LyricsLine {
                    start_time: 1.0,
                    end_time: 3.0,
                    opposite_aligned: false,
                    lead: VocalTrack {
                        start_time: 1.0,
                        end_time: 3.0,
                        syllables: vec![],
                    },
                    background: vec![],
                    text: "夜に駆ける".into(),
                    transliterated_text: None,
                },
                LyricsLine {
                    start_time: 4.0,
                    end_time: 6.0,
                    opposite_aligned: false,
                    lead: VocalTrack {
                        start_time: 4.0,
                        end_time: 6.0,
                        syllables: vec![],
                    },
                    background: vec![],
                    text: "東京".into(),
                    transliterated_text: None,
                },
            ],
        };

        populate_romanization(&mut doc);
        assert_eq!(doc.lines[0].transliterated_text.as_deref(), Some("yoru ni kakeru"));
        assert_eq!(doc.lines[1].transliterated_text.as_deref(), Some("toukyou"));
    }

    #[test]
    fn romanizes_korean_revised_romanization_and_phonology() {
        assert_eq!(
            romanize_line("사랑해", false).as_deref(),
            Some("saranghae")
        );
        assert_eq!(romanize_line("없어", false).as_deref(), Some("eopseo"));
        assert_eq!(romanize_line("없는", false).as_deref(), Some("eomneun"));
        assert_eq!(romanize_line("좋아", false).as_deref(), Some("joa"));
        assert_eq!(romanize_line("좋다", false).as_deref(), Some("jota"));
        assert_eq!(romanize_line("신라", false).as_deref(), Some("silla"));
        assert_eq!(romanize_line("같이", false).as_deref(), Some("gachi"));
        assert_eq!(
            romanize_line("Oh baby 사랑해", false).as_deref(),
            Some("Oh baby saranghae")
        );
    }

    #[test]
    fn romanizes_chinese_pinyin() {
        assert_eq!(
            romanize_line("我爱你", false).as_deref(),
            Some("wo ai ni")
        );
    }

    #[test]
    fn leaves_latin_lines_none_and_preserves_existing_transliteration() {
        assert_eq!(romanize_line("Never gonna give you up", false), None);

        let mut doc = LyricsDocument {
            kind: LyricsKind::Line,
            song_writers: vec![],
            lines: vec![LyricsLine {
                start_time: 1.0,
                end_time: 2.0,
                opposite_aligned: false,
                lead: VocalTrack {
                    start_time: 1.0,
                    end_time: 2.0,
                    syllables: vec![Syllable {
                        text: "愛してる".into(),
                        transliterated_text: Some("custom romaji".into()),
                        start_time: 1.0,
                        end_time: 2.0,
                        is_part_of_word: false,
                    }],
                },
                background: vec![],
                text: "愛してる".into(),
                transliterated_text: Some("custom romaji".into()),
            }],
        };
        populate_romanization(&mut doc);
        assert_eq!(
            doc.lines[0].transliterated_text.as_deref(),
            Some("custom romaji")
        );
        assert_eq!(
            doc.lines[0].lead.syllables[0].transliterated_text.as_deref(),
            Some("custom romaji")
        );
    }

    #[test]
    fn populates_per_syllable_japanese_and_korean_transliteration() {
        let mut doc = LyricsDocument {
            kind: LyricsKind::Syllable,
            song_writers: vec![],
            lines: vec![
                LyricsLine {
                    start_time: 1.0,
                    end_time: 3.0,
                    opposite_aligned: false,
                    lead: VocalTrack {
                        start_time: 1.0,
                        end_time: 3.0,
                        syllables: vec![
                            Syllable {
                                text: "夜".into(),
                                transliterated_text: None,
                                start_time: 1.0,
                                end_time: 1.4,
                                is_part_of_word: true,
                            },
                            Syllable {
                                text: "に".into(),
                                transliterated_text: None,
                                start_time: 1.4,
                                end_time: 1.7,
                                is_part_of_word: true,
                            },
                            Syllable {
                                text: "駆".into(),
                                transliterated_text: None,
                                start_time: 1.7,
                                end_time: 2.1,
                                is_part_of_word: true,
                            },
                            Syllable {
                                text: "け".into(),
                                transliterated_text: None,
                                start_time: 2.1,
                                end_time: 2.5,
                                is_part_of_word: true,
                            },
                            Syllable {
                                text: "る".into(),
                                transliterated_text: None,
                                start_time: 2.5,
                                end_time: 3.0,
                                is_part_of_word: false,
                            },
                        ],
                    },
                    background: vec![],
                    text: "夜に駆ける".into(),
                    transliterated_text: None,
                },
                LyricsLine {
                    start_time: 4.0,
                    end_time: 6.0,
                    opposite_aligned: false,
                    lead: VocalTrack {
                        start_time: 4.0,
                        end_time: 6.0,
                        syllables: vec![
                            Syllable {
                                text: "없".into(),
                                transliterated_text: None,
                                start_time: 4.0,
                                end_time: 5.0,
                                is_part_of_word: true,
                            },
                            Syllable {
                                text: "는".into(),
                                transliterated_text: None,
                                start_time: 5.0,
                                end_time: 6.0,
                                is_part_of_word: false,
                            },
                        ],
                    },
                    background: vec![],
                    text: "없는".into(),
                    transliterated_text: None,
                },
            ],
        };

        populate_romanization(&mut doc);

        let jp_syls: Vec<_> = doc.lines[0]
            .lead
            .syllables
            .iter()
            .map(|s| s.transliterated_text.as_deref().unwrap_or(""))
            .collect();
        assert_eq!(jp_syls, vec!["yoru ", "ni ", "ka", "ke", "ru"]);

        let ko_syls: Vec<_> = doc.lines[1]
            .lead
            .syllables
            .iter()
            .map(|s| s.transliterated_text.as_deref().unwrap_or(""))
            .collect();
        assert_eq!(ko_syls, vec!["eom", "neun"]);
    }
}
