package com.luckymatch.app.data

import android.content.Context
import com.luckymatch.app.audio.CaptureSource
import uniffi.luckymatch_ffi.FfiLyricsSource
import kotlin.math.round

data class AppSettings(
    val fontScale: Float = FONT_SCALE_NORMAL,
    val showBackgroundVocals: Boolean = true,
    val showInstrumentalDots: Boolean = true,
    val dynamicAccent: Boolean = true,
    val defaultSource: CaptureSource = CaptureSource.MIC,
    val autoSyncDefault: Boolean = false,
    val preferredLyricsSource: FfiLyricsSource? = null,
    val holdGapSec: Double = DEFAULT_HOLD_GAP_SEC,
) {
    fun normalized(): AppSettings = copy(
        fontScale = fontScale.coerceIn(MIN_FONT_SCALE, MAX_FONT_SCALE),
        holdGapSec = (round(holdGapSec.coerceIn(MIN_HOLD_GAP_SEC, MAX_HOLD_GAP_SEC) * 10.0) / 10.0),
    )

    companion object {
        const val FONT_SCALE_SMALL = 0.85f
        const val FONT_SCALE_NORMAL = 1.0f
        const val FONT_SCALE_LARGE = 1.2f

        const val MIN_FONT_SCALE = 0.75f
        const val MAX_FONT_SCALE = 1.4f

        const val MIN_HOLD_GAP_SEC = 1.0
        const val MAX_HOLD_GAP_SEC = 5.0
        const val DEFAULT_HOLD_GAP_SEC = 2.5
    }
}

class SettingsStore(context: Context) {
    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    fun load(): AppSettings {
        val fontScale = prefs.getFloat(KEY_FONT_SCALE, AppSettings.FONT_SCALE_NORMAL)
            .coerceIn(AppSettings.MIN_FONT_SCALE, AppSettings.MAX_FONT_SCALE)
        val showBackgroundVocals = prefs.getBoolean(KEY_SHOW_BG_VOCALS, true)
        val showInstrumentalDots = prefs.getBoolean(KEY_SHOW_INST_DOTS, true)
        val dynamicAccent = prefs.getBoolean(KEY_DYNAMIC_ACCENT, true)
        val defaultSource = prefs.getString(KEY_DEFAULT_SOURCE, null)
            ?.let { raw -> CaptureSource.entries.firstOrNull { it.name == raw } }
            ?: CaptureSource.MIC
        val autoSyncDefault = prefs.getBoolean(KEY_AUTO_SYNC_DEFAULT, false)
        val preferredLyricsSource = prefs.getString(KEY_PREFERRED_LYRICS_SOURCE, null)
            ?.let { raw -> FfiLyricsSource.entries.firstOrNull { it.name == raw } }
            ?.takeUnless { it == FfiLyricsSource.CACHE }
        val holdGapSec = prefs.getString(KEY_HOLD_GAP_SEC, null)
            ?.toDoubleOrNull()
            ?.coerceIn(AppSettings.MIN_HOLD_GAP_SEC, AppSettings.MAX_HOLD_GAP_SEC)
            ?: AppSettings.DEFAULT_HOLD_GAP_SEC

        return AppSettings(
            fontScale = fontScale,
            showBackgroundVocals = showBackgroundVocals,
            showInstrumentalDots = showInstrumentalDots,
            dynamicAccent = dynamicAccent,
            defaultSource = defaultSource,
            autoSyncDefault = autoSyncDefault,
            preferredLyricsSource = preferredLyricsSource,
            holdGapSec = holdGapSec,
        ).normalized()
    }

    fun save(settings: AppSettings) {
        val clean = settings.normalized()
        prefs.edit()
            .putFloat(KEY_FONT_SCALE, clean.fontScale)
            .putBoolean(KEY_SHOW_BG_VOCALS, clean.showBackgroundVocals)
            .putBoolean(KEY_SHOW_INST_DOTS, clean.showInstrumentalDots)
            .putBoolean(KEY_DYNAMIC_ACCENT, clean.dynamicAccent)
            .putString(KEY_DEFAULT_SOURCE, clean.defaultSource.name)
            .putBoolean(KEY_AUTO_SYNC_DEFAULT, clean.autoSyncDefault)
            .apply {
                if (clean.preferredLyricsSource != null) {
                    putString(KEY_PREFERRED_LYRICS_SOURCE, clean.preferredLyricsSource.name)
                } else {
                    remove(KEY_PREFERRED_LYRICS_SOURCE)
                }
            }
            .putString(KEY_HOLD_GAP_SEC, clean.holdGapSec.toString())
            .apply()
    }

    companion object {
        private const val PREFS_NAME = "luckymatch_settings"
        private const val KEY_FONT_SCALE = "font_scale"
        private const val KEY_SHOW_BG_VOCALS = "show_background_vocals"
        private const val KEY_SHOW_INST_DOTS = "show_instrumental_dots"
        private const val KEY_DYNAMIC_ACCENT = "dynamic_accent"
        private const val KEY_DEFAULT_SOURCE = "default_source"
        private const val KEY_AUTO_SYNC_DEFAULT = "auto_sync_default"
        private const val KEY_PREFERRED_LYRICS_SOURCE = "preferred_lyrics_source"
        private const val KEY_HOLD_GAP_SEC = "hold_gap_sec"
    }
}
