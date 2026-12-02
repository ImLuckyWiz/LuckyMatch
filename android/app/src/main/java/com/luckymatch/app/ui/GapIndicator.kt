package com.luckymatch.app.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.luckymatch.app.data.AppSettings
import com.luckymatch.app.data.GapAlignment
import com.luckymatch.app.data.GapDirection
import com.luckymatch.app.data.GapIndicatorStyle
import com.luckymatch.app.data.LyricsAlignment
import kotlinx.coroutines.isActive
import java.util.Locale
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.sin

private val WARNING_AMBER = Color(0xFFFF9A3D)
private const val GAP_WARNING_SEC = 1.5
private const val GAP_CUE_SEC = 3.0
private const val PREVIEW_CYCLE_SEC = 7.0
private const val PREVIEW_GAP_DUR_SEC = 4.5

@Composable
fun GapIndicator(
    progress: Double,
    remainingSec: Double,
    posSec: Double,
    settings: AppSettings,
    accentColor: Color,
    modifier: Modifier = Modifier,
) {
    val sz = settings.gapSize.scale
    val p = progress.coerceIn(0.0, 1.0)
    val q = when (settings.gapDirection) {
        GapDirection.FILL -> p
        GapDirection.EMPTY -> 1.0 - p
    }.toFloat().coerceIn(0f, 1f)

    val urgent = settings.gapWarningPulse && remainingSec <= GAP_WARNING_SEC
    val activeColor = if (urgent) WARNING_AMBER else accentColor
    val breathe = if (urgent && !settings.reduceMotion) {
        val wave = (0.5 - 0.5 * cos(posSec * PI * 4.0)).toFloat()
        1f + 0.16f * wave
    } else {
        1f
    }

    val centered = settings.gapAlignment == GapAlignment.CENTER
    val rowHeight = (30f + 20f * sz).dp

    Row(
        modifier = modifier
            .fillMaxWidth()
            .height(rowHeight),
        horizontalArrangement = Arrangement.spacedBy(
            (12f * sz).dp,
            if (centered) Alignment.CenterHorizontally else Alignment.Start,
        ),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        when (settings.gapStyle) {
            GapIndicatorStyle.DOTS -> {
                val dotSize = (14f * sz).dp
                Row(
                    horizontalArrangement = Arrangement.spacedBy((9f * sz).dp),
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.scale(breathe),
                ) {
                    for (i in 0..2) {
                        val f = (q * 3f - i.toFloat()).coerceIn(0f, 1f)
                        Box(
                            modifier = Modifier
                                .size(dotSize)
                                .clip(CircleShape)
                                .background(Color.White.copy(alpha = 0.16f)),
                            contentAlignment = Alignment.Center,
                        ) {
                            if (f > 0.01f) {
                                Box(
                                    modifier = Modifier
                                        .size(dotSize * f)
                                        .clip(CircleShape)
                                        .background(activeColor.copy(alpha = 0.30f + f * 0.70f)),
                                )
                            }
                        }
                    }
                }
            }

            GapIndicatorStyle.WAVE -> {
                val dotSize = (14f * sz).dp
                Row(
                    horizontalArrangement = Arrangement.spacedBy((9f * sz).dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    for (i in 0..4) {
                        val f = (q * 5f - i.toFloat()).coerceIn(0f, 1f)
                        val bounceDp = if (settings.reduceMotion) {
                            0f
                        } else {
                            (-abs(sin(posSec * 4.0 - i * 0.8)) * 9.0 * sz).toFloat()
                        }
                        Box(
                            modifier = Modifier
                                .offset(y = bounceDp.dp)
                                .size(dotSize)
                                .clip(CircleShape)
                                .background(activeColor.copy(alpha = 0.25f + f * 0.75f)),
                        )
                    }
                }
            }

            GapIndicatorStyle.RING -> {
                val ringSize = (44f * sz).dp
                val strokeWidth = (4.5f * sz).dp
                Box(
                    modifier = Modifier
                        .size(ringSize)
                        .scale(breathe),
                    contentAlignment = Alignment.Center,
                ) {
                    Canvas(modifier = Modifier.fillMaxSize()) {
                        val strokePx = strokeWidth.toPx()
                        val inset = strokePx / 2f
                        drawCircle(
                            color = Color.White.copy(alpha = 0.16f),
                            radius = (size.minDimension - strokePx) / 2f,
                            style = Stroke(width = strokePx),
                        )
                        if (q > 0.005f) {
                            drawArc(
                                color = activeColor,
                                startAngle = -90f,
                                sweepAngle = 360f * q,
                                useCenter = false,
                                topLeft = androidx.compose.ui.geometry.Offset(inset, inset),
                                size = androidx.compose.ui.geometry.Size(
                                    size.width - strokePx,
                                    size.height - strokePx,
                                ),
                                style = Stroke(width = strokePx, cap = StrokeCap.Round),
                            )
                        }
                    }
                    if (settings.gapShowCountdown) {
                        val secs = ceil(remainingSec.coerceAtLeast(0.01)).toInt().coerceAtLeast(1)
                        Text(
                            text = secs.toString(),
                            fontSize = (13f * sz).sp,
                            fontWeight = FontWeight.Bold,
                            color = Color.White,
                            style = TextStyle(fontFeatureSettings = "tnum"),
                        )
                    }
                }
            }

            GapIndicatorStyle.BAR -> {
                val barHeight = (8f * sz).dp
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .height(barHeight)
                        .clip(RoundedCornerShape(999.dp))
                        .background(Color.White.copy(alpha = 0.14f)),
                ) {
                    Box(
                        modifier = Modifier
                            .fillMaxHeight()
                            .fillMaxWidth(fraction = q)
                            .clip(RoundedCornerShape(999.dp))
                            .background(activeColor),
                    )
                }
            }
        }

        if (settings.gapShowCountdown && settings.gapStyle != GapIndicatorStyle.RING) {
            Text(
                text = String.format(Locale.US, "%.1fs", remainingSec.coerceAtLeast(0.0)),
                fontSize = (13f * sz).sp,
                fontWeight = FontWeight.SemiBold,
                color = Color.White.copy(alpha = 0.56f),
                style = TextStyle(fontFeatureSettings = "tnum"),
            )
        }

        if (settings.gapShowCue && remainingSec <= GAP_CUE_SEC) {
            val cueDigit = ceil(remainingSec.coerceAtLeast(0.01)).toInt().coerceIn(1, 3)
            Text(
                text = cueDigit.toString(),
                fontSize = (24f * sz).sp,
                fontWeight = FontWeight.ExtraBold,
                color = activeColor,
                style = TextStyle(fontFeatureSettings = "tnum"),
            )
        }
    }
}

@Composable
fun CustomizationLivePreviewCard(
    settings: AppSettings,
    accentColor: Color,
) {
    var previewTimeSec by remember { mutableDoubleStateOf(0.4) }
    var isPlaying by remember { mutableStateOf(true) }

    LaunchedEffect(isPlaying) {
        if (!isPlaying) return@LaunchedEffect
        var lastNanos = 0L
        while (isActive) {
            withFrameNanos { nanos ->
                if (lastNanos != 0L) {
                    val dt = ((nanos - lastNanos) / 1_000_000_000.0).coerceIn(0.0, 0.1)
                    previewTimeSec = (previewTimeSec + dt) % PREVIEW_CYCLE_SEC
                }
                lastNanos = nanos
            }
        }
    }

    val t = previewTimeSec % PREVIEW_CYCLE_SEC
    val inGap = t < PREVIEW_GAP_DUR_SEC
    val centerLyrics = settings.lyricsAlignment == LyricsAlignment.CENTER
    val sweepPct = if (inGap) {
        0f
    } else {
        ((t - PREVIEW_GAP_DUR_SEC) / (PREVIEW_CYCLE_SEC - PREVIEW_GAP_DUR_SEC))
            .toFloat()
            .coerceIn(0f, 1f)
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(Color(0xFF141824).copy(alpha = 0.82f))
            .border(1.dp, Color.White.copy(alpha = 0.09f), RoundedCornerShape(14.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "Live Preview",
                fontSize = 14.sp,
                fontWeight = FontWeight.Bold,
                color = Color.White,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                TextButton(onClick = { isPlaying = !isPlaying }) {
                    Text(
                        text = if (isPlaying) "Pause" else "Play",
                        fontSize = 12.sp,
                        color = accentColor,
                    )
                }
                TextButton(
                    onClick = {
                        previewTimeSec = 0.0
                        isPlaying = true
                    },
                ) {
                    Text(
                        text = "Replay",
                        fontSize = 12.sp,
                        color = Color.White.copy(alpha = 0.8f),
                    )
                }
            }
        }

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(10.dp))
                .background(Color(0xFF070A10).copy(alpha = 0.86f))
                .border(1.dp, Color.White.copy(alpha = 0.08f), RoundedCornerShape(10.dp))
                .padding(horizontal = 14.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = "Hold on to the silence",
                fontSize = (14f * settings.fontScale).coerceAtMost(17f).sp,
                fontWeight = FontWeight.SemiBold,
                color = Color.White.copy(alpha = 0.36f),
                textAlign = if (centerLyrics) TextAlign.Center else TextAlign.Start,
                modifier = Modifier.fillMaxWidth(),
            )

            val animMs = if (settings.reduceMotion) 150 else 350
            AnimatedVisibility(
                visible = inGap && settings.gapIndicatorEnabled,
                enter = expandVertically(tween(animMs)) + fadeIn(tween(animMs)),
                exit = shrinkVertically(tween(animMs)) + fadeOut(tween(animMs)),
            ) {
                GapIndicator(
                    progress = (t / PREVIEW_GAP_DUR_SEC).coerceIn(0.0, 1.0),
                    remainingSec = (PREVIEW_GAP_DUR_SEC - t).coerceAtLeast(0.0),
                    posSec = t,
                    settings = settings,
                    accentColor = accentColor,
                )
            }

            val nextText = "Now let the music take control"
            val nextSize = (18f * settings.fontScale).coerceAtMost(22f).sp
            if (inGap) {
                Text(
                    text = nextText,
                    fontSize = nextSize,
                    fontWeight = FontWeight.Bold,
                    color = Color.White.copy(alpha = 0.72f),
                    textAlign = if (centerLyrics) TextAlign.Center else TextAlign.Start,
                    modifier = Modifier.fillMaxWidth(),
                )
            } else {
                Box(
                    modifier = Modifier.fillMaxWidth(),
                    contentAlignment = if (centerLyrics) Alignment.Center else Alignment.CenterStart,
                ) {
                    Box {
                        Text(
                            text = nextText,
                            fontSize = nextSize,
                            fontWeight = FontWeight.Bold,
                            color = Color.White.copy(alpha = 0.30f),
                        )
                        Text(
                            text = nextText,
                            fontSize = nextSize,
                            fontWeight = FontWeight.Bold,
                            color = Color.White,
                            modifier = Modifier.drawWithContent {
                                if (sweepPct > 0f) {
                                    clipRect(right = size.width * sweepPct) {
                                        this@drawWithContent.drawContent()
                                    }
                                }
                            },
                        )
                    }
                }
            }
        }
        Spacer(modifier = Modifier.height(0.dp))
    }
}
