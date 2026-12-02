package com.luckymatch.app.data

import android.content.Context
import android.provider.Settings
import androidx.compose.ui.graphics.Color
import com.luckymatch.app.audio.CaptureSource
import uniffi.luckymatch_ffi.FfiGapConfig
import uniffi.luckymatch_ffi.FfiLyricsSource
import java.util.Locale
import kotlin.math.round

enum class GapIndicatorStyle(val label: String) {
    DOTS("Dots"),
    WAVE("Wave"),
    RING("Ring"),
    BAR("Bar"),
}

enum class GapDirection(val label: String) {
    FILL("Fills up"),
    EMPTY("Empties"),
}

enum class GapSize(val label: String, val scale: Float) {
    SMALL("S", 0.75f),
    MEDIUM("M", 1.0f),
    LARGE("L", 1.4f),
}

enum class GapAlignment(val label: String) {
    LEFT("Left"),
    CENTER("Center"),
}

enum class LyricsAlignment(val label: String) {
    DEFAULT("Default (Duets)"),
    CENTER("Center"),
}

enum class RomanizationMode(val label: String) {
    OFF("Off"),
    SUBTITLES("Subtitles"),
    REPLACE("Replace"),
}

enum class AccentPreset(val label: String, val colorLong: Long?) {
    DYNAMIC("Dynamic", null),
    SKY("Sky", 0xFF2F9BFF),
    VIOLET("Violet", 0xFF7C5CFF),
    EMERALD("Emerald", 0xFF2BB673),
    PINK("Pink", 0xFFE8508A),
    AMBER("Amber", 0xFFFF9A3D),
    CUSTOM("Custom", null);

    companion object {
        val FIXED_SWATCHES: List<AccentPreset> = listOf(SKY, VIOLET, EMERALD, PINK, AMBER)
    }
}

fun parseAccentHexOrNull(raw: String): Color? {
    val clean = raw.trim().removePrefix("#")
    if (clean.length != 6 || clean.any { !it.isDigit() && it.lowercaseChar() !in 'a'..'f' }) {
        return null
    }
    val rgb = clean.toLongOrNull(16) ?: return null
    return Color(0xFF000000L or rgb)
}

fun normalizeAccentHex(raw: String): String? {
    val clean = raw.trim().removePrefix("#")
    if (clean.length != 6 || clean.any { !it.isDigit() && it.lowercaseChar() !in 'a'..'f' }) {
        return null
    }
    return "#" + clean.uppercase(Locale.US)
}

data class AppSettings(
    val fontScale: Float = FONT_SCALE_NORMAL,
    val showBackgroundVocals: Boolean = true,
    val gapIndicatorEnabled: Boolean = true,
    val gapStyle: GapIndicatorStyle = GapIndicatorStyle.DOTS,
    val gapShowCountdown: Boolean = false,
    val gapShowCue: Boolean = false,
    val gapDirection: GapDirection = GapDirection.FILL,
    val gapMinSec: Double = DEFAULT_GAP_MIN_SEC,
    val gapShowIntro: Boolean = true,
    val gapWarningPulse: Boolean = true,
    val gapSize: GapSize = GapSize.MEDIUM,
    val gapAlignment: GapAlignment = GapAlignment.LEFT,
    val lyricsAlignment: LyricsAlignment = LyricsAlignment.DEFAULT,
    val romanizationMode: RomanizationMode = RomanizationMode.SUBTITLES,
    val accentPreset: AccentPreset = AccentPreset.DYNAMIC,
    val customAccentHex: String = DEFAULT_CUSTOM_ACCENT_HEX,
    val reduceMotion: Boolean = false,
    val defaultSource: CaptureSource = CaptureSource.MIC,
    val autoSyncDefault: Boolean = false,
    val preferredLyricsSource: FfiLyricsSource? = null,
) {
    val dynamicAccent: Boolean
        get() = accentPreset == AccentPreset.DYNAMIC

    fun normalized(): AppSettings = copy(
        fontScale = fontScale.coerceIn(MIN_FONT_SCALE, MAX_FONT_SCALE),
        gapMinSec = (round(gapMinSec.coerceIn(MIN_GAP_SEC, MAX_GAP_SEC) * 10.0) / 10.0),
        customAccentHex = normalizeAccentHex(customAccentHex) ?: DEFAULT_CUSTOM_ACCENT_HEX,
    )

    fun toFfiGapConfig(): FfiGapConfig = FfiGapConfig(
        minGapSec = gapMinSec,
        showIntro = gapShowIntro,
        leadInSec = GAP_LEAD_IN_SEC,
    )

    fun resolveAccentColor(extractedAlbumColor: Color?, defaultColor: Color): Color = when (accentPreset) {
        AccentPreset.DYNAMIC -> extractedAlbumColor ?: defaultColor
        AccentPreset.CUSTOM -> parseAccentHexOrNull(customAccentHex) ?: defaultColor
        else -> accentPreset.colorLong?.let { Color(it) } ?: defaultColor
    }

    companion object {
        const val FONT_SCALE_SMALL = 0.85f
        const val FONT_SCALE_NORMAL = 1.0f
        const val FONT_SCALE_LARGE = 1.2f

        const val MIN_FONT_SCALE = 0.75f
        const val MAX_FONT_SCALE = 1.4f

        const val MIN_GAP_SEC = 1.5
        const val MAX_GAP_SEC = 10.0
        const val DEFAULT_GAP_MIN_SEC = 4.0
        const val GAP_LEAD_IN_SEC = 0.5
        const val DEFAULT_CUSTOM_ACCENT_HEX = "#7C5CFF"
    }
}

class SettingsStore(private val context: Context) {
    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    fun load(): AppSettings {
        val fontScale = prefs.getFloat(KEY_FONT_SCALE, AppSettings.FONT_SCALE_NORMAL)
            .coerceIn(AppSettings.MIN_FONT_SCALE, AppSettings.MAX_FONT_SCALE)
        val showBackgroundVocals = prefs.getBoolean(KEY_SHOW_BG_VOCALS, true)

        val gapIndicatorEnabled = if (prefs.contains(KEY_GAP_ENABLED)) {
            prefs.getBoolean(KEY_GAP_ENABLED, true)
        } else {
            prefs.getBoolean(LEGACY_KEY_SHOW_INST_DOTS, true)
        }

        val gapStyle = prefs.getString(KEY_GAP_STYLE, null)
            ?.let { raw -> GapIndicatorStyle.entries.firstOrNull { it.name == raw } }
            ?: GapIndicatorStyle.DOTS
        val gapShowCountdown = prefs.getBoolean(KEY_GAP_COUNTDOWN, false)
        val gapShowCue = prefs.getBoolean(KEY_GAP_CUE, false)
        val gapDirection = prefs.getString(KEY_GAP_DIRECTION, null)
            ?.let { raw -> GapDirection.entries.firstOrNull { it.name == raw } }
            ?: GapDirection.FILL

        val gapMinSec = if (prefs.contains(KEY_GAP_MIN_SEC)) {
            prefs.getString(KEY_GAP_MIN_SEC, null)?.toDoubleOrNull()
        } else {
            prefs.getString(LEGACY_KEY_HOLD_GAP_SEC, null)?.toDoubleOrNull()
        }?.coerceIn(AppSettings.MIN_GAP_SEC, AppSettings.MAX_GAP_SEC)
            ?: AppSettings.DEFAULT_GAP_MIN_SEC

        val gapShowIntro = prefs.getBoolean(KEY_GAP_INTRO, true)
        val gapWarningPulse = prefs.getBoolean(KEY_GAP_WARNING, true)
        val gapSize = prefs.getString(KEY_GAP_SIZE, null)
            ?.let { raw -> GapSize.entries.firstOrNull { it.name == raw } }
            ?: GapSize.MEDIUM
        val gapAlignment = prefs.getString(KEY_GAP_ALIGN, null)
            ?.let { raw -> GapAlignment.entries.firstOrNull { it.name == raw } }
            ?: GapAlignment.LEFT
        val lyricsAlignment = prefs.getString(KEY_LYRICS_ALIGN, null)
            ?.let { raw -> LyricsAlignment.entries.firstOrNull { it.name == raw } }
            ?: LyricsAlignment.DEFAULT
        val romanizationMode = prefs.getString(KEY_ROMANIZATION_MODE, null)
            ?.let { raw -> RomanizationMode.entries.firstOrNull { it.name == raw } }
            ?: RomanizationMode.SUBTITLES

        val accentPreset = prefs.getString(KEY_ACCENT_PRESET, null)
            ?.let { raw -> AccentPreset.entries.firstOrNull { it.name == raw } }
            ?: run {
                if (prefs.contains(LEGACY_KEY_DYNAMIC_ACCENT) && !prefs.getBoolean(LEGACY_KEY_DYNAMIC_ACCENT, true)) {
                    AccentPreset.SKY
                } else {
                    AccentPreset.DYNAMIC
                }
            }
        val customAccentHex = prefs.getString(KEY_CUSTOM_ACCENT_HEX, AppSettings.DEFAULT_CUSTOM_ACCENT_HEX)
            ?: AppSettings.DEFAULT_CUSTOM_ACCENT_HEX

        val reduceMotion = if (prefs.contains(KEY_REDUCE_MOTION)) {
            prefs.getBoolean(KEY_REDUCE_MOTION, false)
        } else {
            runCatching {
                Settings.Global.getFloat(
                    context.contentResolver,
                    Settings.Global.ANIMATOR_DURATION_SCALE,
                    1f,
                ) == 0f
            }.getOrDefault(false)
        }

        val defaultSource = prefs.getString(KEY_DEFAULT_SOURCE, null)
            ?.let { raw -> CaptureSource.entries.firstOrNull { it.name == raw } }
            ?: CaptureSource.MIC
        val autoSyncDefault = prefs.getBoolean(KEY_AUTO_SYNC_DEFAULT, false)
        val preferredLyricsSource = prefs.getString(KEY_PREFERRED_LYRICS_SOURCE, null)
            ?.let { raw -> FfiLyricsSource.entries.firstOrNull { it.name == raw } }
            ?.takeUnless { it == FfiLyricsSource.CACHE }

        return AppSettings(
            fontScale = fontScale,
            showBackgroundVocals = showBackgroundVocals,
            gapIndicatorEnabled = gapIndicatorEnabled,
            gapStyle = gapStyle,
            gapShowCountdown = gapShowCountdown,
            gapShowCue = gapShowCue,
            gapDirection = gapDirection,
            gapMinSec = gapMinSec,
            gapShowIntro = gapShowIntro,
            gapWarningPulse = gapWarningPulse,
            gapSize = gapSize,
            gapAlignment = gapAlignment,
            lyricsAlignment = lyricsAlignment,
            romanizationMode = romanizationMode,
            accentPreset = accentPreset,
            customAccentHex = customAccentHex,
            reduceMotion = reduceMotion,
            defaultSource = defaultSource,
            autoSyncDefault = autoSyncDefault,
            preferredLyricsSource = preferredLyricsSource,
        ).normalized()
    }

    fun save(settings: AppSettings) {
        val clean = settings.normalized()
        prefs.edit()
            .putFloat(KEY_FONT_SCALE, clean.fontScale)
            .putBoolean(KEY_SHOW_BG_VOCALS, clean.showBackgroundVocals)
            .putBoolean(KEY_GAP_ENABLED, clean.gapIndicatorEnabled)
            .putString(KEY_GAP_STYLE, clean.gapStyle.name)
            .putBoolean(KEY_GAP_COUNTDOWN, clean.gapShowCountdown)
            .putBoolean(KEY_GAP_CUE, clean.gapShowCue)
            .putString(KEY_GAP_DIRECTION, clean.gapDirection.name)
            .putString(KEY_GAP_MIN_SEC, clean.gapMinSec.toString())
            .putBoolean(KEY_GAP_INTRO, clean.gapShowIntro)
            .putBoolean(KEY_GAP_WARNING, clean.gapWarningPulse)
            .putString(KEY_GAP_SIZE, clean.gapSize.name)
            .putString(KEY_GAP_ALIGN, clean.gapAlignment.name)
            .putString(KEY_LYRICS_ALIGN, clean.lyricsAlignment.name)
            .putString(KEY_ROMANIZATION_MODE, clean.romanizationMode.name)
            .putString(KEY_ACCENT_PRESET, clean.accentPreset.name)
            .putString(KEY_CUSTOM_ACCENT_HEX, clean.customAccentHex)
            .putBoolean(KEY_REDUCE_MOTION, clean.reduceMotion)
            .putString(KEY_DEFAULT_SOURCE, clean.defaultSource.name)
            .putBoolean(KEY_AUTO_SYNC_DEFAULT, clean.autoSyncDefault)
            .apply {
                if (clean.preferredLyricsSource != null) {
                    putString(KEY_PREFERRED_LYRICS_SOURCE, clean.preferredLyricsSource.name)
                } else {
                    remove(KEY_PREFERRED_LYRICS_SOURCE)
                }
            }
            .apply()
    }

    companion object {
        private const val PREFS_NAME = "luckymatch_settings"
        private const val KEY_FONT_SCALE = "font_scale"
        private const val KEY_SHOW_BG_VOCALS = "show_background_vocals"
        private const val KEY_GAP_ENABLED = "gap_indicator_enabled"
        private const val KEY_GAP_STYLE = "gap_style"
        private const val KEY_GAP_COUNTDOWN = "gap_show_countdown"
        private const val KEY_GAP_CUE = "gap_show_cue"
        private const val KEY_GAP_DIRECTION = "gap_direction"
        private const val KEY_GAP_MIN_SEC = "gap_min_sec"
        private const val KEY_GAP_INTRO = "gap_show_intro"
        private const val KEY_GAP_WARNING = "gap_warning_pulse"
        private const val KEY_GAP_SIZE = "gap_size"
        private const val KEY_GAP_ALIGN = "gap_alignment"
        private const val KEY_LYRICS_ALIGN = "lyrics_alignment"
        private const val KEY_ROMANIZATION_MODE = "romanization_mode"
        private const val KEY_ACCENT_PRESET = "accent_preset"
        private const val KEY_CUSTOM_ACCENT_HEX = "custom_accent_hex"
        private const val KEY_REDUCE_MOTION = "reduce_motion"
        private const val KEY_DEFAULT_SOURCE = "default_source"
        private const val KEY_AUTO_SYNC_DEFAULT = "auto_sync_default"
        private const val KEY_PREFERRED_LYRICS_SOURCE = "preferred_lyrics_source"

        // Legacy keys migrated transparently on first load
        private const val LEGACY_KEY_SHOW_INST_DOTS = "show_instrumental_dots"
        private const val LEGACY_KEY_HOLD_GAP_SEC = "hold_gap_sec"
        private const val LEGACY_KEY_DYNAMIC_ACCENT = "dynamic_accent"
    }
}
