package com.luckymatch.app.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.luckymatch.app.data.AppSettings
import com.luckymatch.app.data.LyricsAlignment
import com.luckymatch.app.data.RomanizationMode
import uniffi.luckymatch_ffi.FfiLyricsDocument
import uniffi.luckymatch_ffi.FfiSyllableProgress
import uniffi.luckymatch_ffi.FfiSyncSnapshot
import kotlin.math.abs

private enum class LyricsTextAlign {
    LEFT,
    CENTER,
    RIGHT,
}

fun expandForWrapping(syllables: List<FfiSyllableProgress>): List<List<FfiSyllableProgress>> {
    val flat = ArrayList<FfiSyllableProgress>(syllables.size)
    for (syl in syllables) {
        val words = syl.text.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }
        if (words.size <= 1) {
            flat.add(syl)
            continue
        }
        val totalChars = words.sumOf { it.length.coerceAtLeast(1) }.coerceAtLeast(1)
        val overall = syl.progress.coerceIn(0.0, 1.0)
        var offsetChars = 0
        words.forEachIndexed { idx, word ->
            val charLen = word.length.coerceAtLeast(1)
            val startFrac = offsetChars.toDouble() / totalChars.toDouble()
            val endFrac = (offsetChars + charLen).toDouble() / totalChars.toDouble()
            val span = (endFrac - startFrac).coerceAtLeast(1e-6)
            val wordProgress = ((overall - startFrac) / span).coerceIn(0.0, 1.0)
            offsetChars += charLen
            val isLast = idx == words.lastIndex
            flat.add(
                FfiSyllableProgress(
                    text = word,
                    transliteratedText = null,
                    progress = wordProgress,
                    isPartOfWord = if (isLast) syl.isPartOfWord else false,
                )
            )
        }
    }

    val groups = ArrayList<List<FfiSyllableProgress>>()
    var current = ArrayList<FfiSyllableProgress>()
    for (syl in flat) {
        current.add(syl)
        if (!syl.isPartOfWord) {
            groups.add(current)
            current = ArrayList()
        }
    }
    if (current.isNotEmpty()) {
        groups.add(current)
    }
    return groups
}

fun romanizedSyllablesForDisplay(
    syllables: List<FfiSyllableProgress>,
    lineTranslit: String?,
): List<FfiSyllableProgress>? {
    val hasSylTranslit = syllables.any { !it.transliteratedText.isNullOrBlank() }
    if (hasSylTranslit) {
        val out = ArrayList<FfiSyllableProgress>(syllables.size)
        for (syl in syllables) {
            val raw = syl.transliteratedText ?: syl.text
            val endsWord = raw.lastOrNull()?.isWhitespace() == true
            val trimmed = raw.trim()
            if (trimmed.isEmpty()) {
                if (endsWord && out.isNotEmpty()) {
                    val last = out.removeAt(out.lastIndex)
                    out.add(last.copy(isPartOfWord = false))
                }
                continue
            }
            out.add(
                FfiSyllableProgress(
                    text = trimmed,
                    transliteratedText = null,
                    progress = syl.progress,
                    isPartOfWord = if (endsWord) false else syl.isPartOfWord,
                )
            )
        }
        return out.takeIf { it.isNotEmpty() }
    }

    val tr = lineTranslit?.trim()?.takeIf { it.isNotEmpty() } ?: return null
    val totalWeight = syllables.sumOf { it.text.length.coerceAtLeast(1) }.coerceAtLeast(1)
    val weightedSum = syllables.sumOf {
        it.progress.coerceIn(0.0, 1.0) * it.text.length.coerceAtLeast(1).toDouble()
    }
    val progress = if (syllables.isEmpty()) 0.0 else (weightedSum / totalWeight.toDouble()).coerceIn(0.0, 1.0)
    return listOf(
        FfiSyllableProgress(
            text = tr,
            transliteratedText = null,
            progress = progress,
            isPartOfWord = false,
        )
    )
}

@Composable
fun LyricsStage(
    document: FfiLyricsDocument,
    snapshot: FfiSyncSnapshot?,
    posSec: Double,
    accentColor: Color,
    settings: AppSettings,
    modifier: Modifier = Modifier,
) {
    val view = LocalView.current
    DisposableEffect(view) {
        val previous = view.keepScreenOn
        view.keepScreenOn = true
        onDispose {
            view.keepScreenOn = previous
        }
    }

    val focus = snapshot?.focusIndex?.toInt() ?: 0
    val active = snapshot?.activeIndex?.toInt()
    val inGap = snapshot?.inInstrumentalGap ?: false
    val activeGap = snapshot?.gap
    val afterLastLine = snapshot?.afterLastLine ?: false
    val fontScale = settings.fontScale
    val centerLyrics = settings.lyricsAlignment == LyricsAlignment.CENTER
    val animMs = if (settings.reduceMotion) 150 else 380

    val start = (focus - 2).coerceAtLeast(0)
    val end = (focus + 4).coerceAtMost(document.lines.size)

    Column(
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = 24.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.Center,
    ) {
        for (idx in start until end) {
            val showGapHere = settings.gapIndicatorEnabled &&
                activeGap != null &&
                activeGap.nextLineIndex.toInt() == idx

            AnimatedVisibility(
                visible = showGapHere,
                enter = expandVertically(tween(animMs)) + fadeIn(tween(animMs)),
                exit = shrinkVertically(tween(animMs)) + fadeOut(tween(animMs)),
            ) {
                val gap = activeGap ?: return@AnimatedVisibility
                Column(modifier = Modifier.fillMaxWidth()) {
                    GapIndicator(
                        progress = gap.progress,
                        remainingSec = gap.remainingSec,
                        posSec = posSec,
                        settings = settings,
                        accentColor = accentColor,
                    )
                    Spacer(modifier = Modifier.height(10.dp))
                }
            }

            val line = document.lines[idx]
            val isActive = active == idx && !inGap && !afterLastLine
            val dist = abs(idx - focus)
            val lineAlign = when {
                centerLyrics -> LyricsTextAlign.CENTER
                line.oppositeAligned -> LyricsTextAlign.RIGHT
                else -> LyricsTextAlign.LEFT
            }

            val romanMode = settings.romanizationMode
            val lineTr = line.transliteratedText?.trim()?.takeIf { it.isNotEmpty() }

            if (isActive && snapshot != null) {
                Column(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalAlignment = when (lineAlign) {
                        LyricsTextAlign.CENTER -> Alignment.CenterHorizontally
                        LyricsTextAlign.RIGHT -> Alignment.End
                        LyricsTextAlign.LEFT -> Alignment.Start
                    },
                ) {
                    val leadRom = if (romanMode == RomanizationMode.OFF) {
                        null
                    } else {
                        romanizedSyllablesForDisplay(snapshot.leadSyllables, lineTr)
                    }

                    when (romanMode) {
                        RomanizationMode.OFF -> {
                            SyllableLine(
                                syllables = snapshot.leadSyllables,
                                fontSize = (27f * fontScale).sp,
                                fontWeight = FontWeight.Bold,
                                litColor = Color.White,
                                unlitColor = Color.White.copy(alpha = 0.30f),
                                align = lineAlign,
                                liftActive = true,
                            )
                        }
                        RomanizationMode.SUBTITLES -> {
                            SyllableLine(
                                syllables = snapshot.leadSyllables,
                                fontSize = (27f * fontScale).sp,
                                fontWeight = FontWeight.Bold,
                                litColor = Color.White,
                                unlitColor = Color.White.copy(alpha = 0.30f),
                                align = lineAlign,
                                liftActive = true,
                            )
                            if (leadRom != null) {
                                Spacer(modifier = Modifier.height(4.dp))
                                SyllableLine(
                                    syllables = leadRom,
                                    fontSize = (27f * 0.60f * fontScale).coerceAtLeast(12f).sp,
                                    fontWeight = FontWeight.Medium,
                                    litColor = Color.White.copy(alpha = 0.87f),
                                    unlitColor = Color.White.copy(alpha = 0.35f),
                                    align = lineAlign,
                                    liftActive = false,
                                )
                            }
                        }
                        RomanizationMode.REPLACE -> {
                            SyllableLine(
                                syllables = leadRom ?: snapshot.leadSyllables,
                                fontSize = (27f * fontScale).sp,
                                fontWeight = FontWeight.Bold,
                                litColor = Color.White,
                                unlitColor = Color.White.copy(alpha = 0.30f),
                                align = lineAlign,
                                liftActive = true,
                            )
                        }
                    }

                    if (settings.showBackgroundVocals) {
                        for (bg in snapshot.backgroundLines) {
                            val bgRom = if (romanMode == RomanizationMode.OFF) {
                                null
                            } else {
                                romanizedSyllablesForDisplay(bg, null)
                            }
                            Spacer(modifier = Modifier.height(4.dp))
                            when (romanMode) {
                                RomanizationMode.OFF -> {
                                    SyllableLine(
                                        syllables = bg,
                                        fontSize = (17f * fontScale).sp,
                                        fontWeight = FontWeight.SemiBold,
                                        litColor = Color(0xFF9BE7FF),
                                        unlitColor = Color(0xFF9BE7FF).copy(alpha = 0.28f),
                                        align = lineAlign,
                                        liftActive = false,
                                    )
                                }
                                RomanizationMode.SUBTITLES -> {
                                    SyllableLine(
                                        syllables = bg,
                                        fontSize = (17f * fontScale).sp,
                                        fontWeight = FontWeight.SemiBold,
                                        litColor = Color(0xFF9BE7FF),
                                        unlitColor = Color(0xFF9BE7FF).copy(alpha = 0.28f),
                                        align = lineAlign,
                                        liftActive = false,
                                    )
                                    if (bgRom != null) {
                                        Spacer(modifier = Modifier.height(2.dp))
                                        SyllableLine(
                                            syllables = bgRom,
                                            fontSize = (17f * 0.72f * fontScale).coerceAtLeast(11f).sp,
                                            fontWeight = FontWeight.Medium,
                                            litColor = Color(0xFF9BE7FF).copy(alpha = 0.80f),
                                            unlitColor = Color(0xFF9BE7FF).copy(alpha = 0.26f),
                                            align = lineAlign,
                                            liftActive = false,
                                        )
                                    }
                                }
                                RomanizationMode.REPLACE -> {
                                    SyllableLine(
                                        syllables = bgRom ?: bg,
                                        fontSize = (17f * fontScale).sp,
                                        fontWeight = FontWeight.SemiBold,
                                        litColor = Color(0xFF9BE7FF),
                                        unlitColor = Color(0xFF9BE7FF).copy(alpha = 0.28f),
                                        align = lineAlign,
                                        liftActive = false,
                                    )
                                }
                            }
                        }
                    }
                }
            } else {
                val (fontSize, baseAlpha) = when (dist) {
                    0 -> (23f * fontScale).sp to 0.72f
                    1 -> (19f * fontScale).sp to 0.44f
                    2 -> (16.5f * fontScale).sp to 0.24f
                    else -> (15f * fontScale).sp to 0.14f
                }
                val isPast = active != null && (idx < active || (idx == active && afterLastLine))
                val finalAlpha = if (isPast) baseAlpha * 0.72f else baseAlpha
                val composeAlign = when (lineAlign) {
                    LyricsTextAlign.CENTER -> TextAlign.Center
                    LyricsTextAlign.RIGHT -> TextAlign.End
                    LyricsTextAlign.LEFT -> TextAlign.Start
                }
                val primaryText = when (romanMode) {
                    RomanizationMode.REPLACE -> lineTr ?: line.text
                    RomanizationMode.OFF, RomanizationMode.SUBTITLES -> line.text
                }

                Column(modifier = Modifier.fillMaxWidth()) {
                    Text(
                        text = primaryText,
                        fontSize = fontSize,
                        fontWeight = FontWeight.SemiBold,
                        color = Color.White.copy(alpha = finalAlpha),
                        lineHeight = fontSize * 1.25f,
                        textAlign = composeAlign,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    if (romanMode == RomanizationMode.SUBTITLES && lineTr != null) {
                        Spacer(modifier = Modifier.height(2.dp))
                        val subSize = (fontSize.value * 0.66f).coerceAtLeast(11f).sp
                        Text(
                            text = lineTr,
                            fontSize = subSize,
                            fontWeight = FontWeight.Medium,
                            color = Color.White.copy(alpha = (finalAlpha * 0.78f).coerceAtMost(0.65f)),
                            lineHeight = subSize * 1.2f,
                            textAlign = composeAlign,
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                }
            }

            if (idx + 1 < end) {
                Spacer(modifier = Modifier.height(16.dp))
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SyllableLine(
    syllables: List<FfiSyllableProgress>,
    fontSize: TextUnit,
    fontWeight: FontWeight,
    litColor: Color,
    unlitColor: Color,
    align: LyricsTextAlign,
    liftActive: Boolean,
) {
    val wordGroups = remember(syllables) { expandForWrapping(syllables) }
    val horizontalSpacing = (fontSize.value * 0.26f).dp

    FlowRow(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = when (align) {
            LyricsTextAlign.CENTER -> Arrangement.spacedBy(horizontalSpacing, Alignment.CenterHorizontally)
            LyricsTextAlign.RIGHT -> Arrangement.spacedBy(horizontalSpacing, Alignment.End)
            LyricsTextAlign.LEFT -> Arrangement.spacedBy(horizontalSpacing, Alignment.Start)
        },
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        for (group in wordGroups) {
            Row(verticalAlignment = Alignment.Bottom) {
                for (syl in group) {
                    val pct = syl.progress.coerceIn(0.0, 1.0).toFloat()
                    val sweeping = liftActive && pct > 0f && pct < 1f
                    Box(
                        modifier = if (sweeping) Modifier.offset(y = (-1.5).dp) else Modifier
                    ) {
                        Text(
                            text = syl.text,
                            fontSize = fontSize,
                            fontWeight = fontWeight,
                            color = unlitColor,
                            softWrap = false,
                        )
                        Text(
                            text = syl.text,
                            fontSize = fontSize,
                            fontWeight = fontWeight,
                            color = litColor,
                            softWrap = false,
                            modifier = Modifier.drawWithContent {
                                if (pct > 0f) {
                                    clipRect(right = size.width * pct) {
                                        this@drawWithContent.drawContent()
                                    }
                                }
                            },
                        )
                    }
                }
            }
        }
    }
}
