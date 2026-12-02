package com.luckymatch.app.ui

import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.DeleteOutline
import androidx.compose.material.icons.filled.Visibility
import androidx.compose.material.icons.filled.VisibilityOff
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.luckymatch.app.BuildConfig
import com.luckymatch.app.audio.CaptureSource
import com.luckymatch.app.data.AccentPreset
import com.luckymatch.app.data.AppSettings
import com.luckymatch.app.data.Credentials
import com.luckymatch.app.data.GapAlignment
import com.luckymatch.app.data.GapDirection
import com.luckymatch.app.data.GapIndicatorStyle
import com.luckymatch.app.data.GapSize
import com.luckymatch.app.data.LyricsAlignment
import com.luckymatch.app.data.RomanizationMode
import com.luckymatch.app.data.normalizeAccentHex
import com.luckymatch.app.data.parseAccentHexOrNull
import uniffi.luckymatch_ffi.FfiLyricsSource
import java.io.File
import java.util.Locale
import kotlin.math.abs
import kotlin.math.round

private enum class SettingsTab(val label: String) {
    CUSTOMIZATION("Customization"),
    GENERAL("General"),
    KEYS("Keys"),
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun SettingsScreen(
    credentials: Credentials,
    settings: AppSettings,
    lyricsCacheCount: Int,
    updateState: UpdateState,
    accentColor: Color,
    onSaveCredentials: (Credentials) -> Unit,
    onUpdateSettings: (AppSettings) -> Unit,
    onClearLyricsCache: () -> Unit,
    onCheckForUpdates: () -> Unit,
    onDownloadUpdate: () -> Unit,
    onInstallApk: (File) -> Unit,
    onBack: () -> Unit,
) {
    BackHandler(onBack = onBack)

    var selectedTab by remember { mutableStateOf(SettingsTab.CUSTOMIZATION) }
    var spotifyId by remember(credentials) { mutableStateOf(credentials.spotifyClientId) }
    var spotifySecret by remember(credentials) { mutableStateOf(credentials.spotifyClientSecret) }
    var spicyKey by remember(credentials) { mutableStateOf(credentials.spicyLyricsApiKey) }
    var showSpotifySecret by remember { mutableStateOf(false) }
    var showSpicyKey by remember { mutableStateOf(false) }
    var keysSavedNotice by remember { mutableStateOf(false) }
    var customHexInput by remember(settings.customAccentHex) { mutableStateOf(settings.customAccentHex) }

    val topBg = remember(accentColor) {
        val base = Color(0xFF0D0F15)
        val mix = 0.24f
        Color(
            red = base.red * (1f - mix) + accentColor.red * mix,
            green = base.green * (1f - mix) + accentColor.green * mix,
            blue = base.blue * (1f - mix) + accentColor.blue * mix,
            alpha = 1f,
        )
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Brush.verticalGradient(listOf(topBg, Color(0xFF080A0F))))
    ) {
        Scaffold(
            containerColor = Color.Transparent,
            topBar = {
                TopAppBar(
                    title = {
                        Text(
                            text = "Settings",
                            fontSize = 19.sp,
                            fontWeight = FontWeight.Bold,
                            color = Color.White,
                        )
                    },
                    navigationIcon = {
                        IconButton(onClick = onBack) {
                            Icon(
                                imageVector = Icons.AutoMirrored.Filled.ArrowBack,
                                contentDescription = "Back",
                                tint = Color.White,
                            )
                        }
                    },
                    colors = TopAppBarDefaults.topAppBarColors(
                        containerColor = Color.Transparent,
                        scrolledContainerColor = Color(0xFF0D0F15).copy(alpha = 0.92f),
                    ),
                )
            },
        ) { innerPadding ->
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding)
                    .navigationBarsPadding(),
            ) {
                // 3-tab selector bar
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 6.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(Color(0xFF141824).copy(alpha = 0.85f))
                        .border(1.dp, Color.White.copy(alpha = 0.09f), RoundedCornerShape(12.dp))
                        .padding(4.dp),
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    for (tab in SettingsTab.entries) {
                        val active = selectedTab == tab
                        Box(
                            modifier = Modifier
                                .weight(1f)
                                .clip(RoundedCornerShape(9.dp))
                                .background(if (active) accentColor.copy(alpha = 0.28f) else Color.Transparent)
                                .then(
                                    if (active) {
                                        Modifier.border(
                                            1.dp,
                                            accentColor.copy(alpha = 0.75f),
                                            RoundedCornerShape(9.dp),
                                        )
                                    } else {
                                        Modifier
                                    }
                                )
                                .clickable { selectedTab = tab }
                                .padding(vertical = 8.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = tab.label,
                                fontSize = 13.sp,
                                fontWeight = if (active) FontWeight.Bold else FontWeight.Medium,
                                color = if (active) Color.White else Color.White.copy(alpha = 0.65f),
                                textAlign = TextAlign.Center,
                            )
                        }
                    }
                }

                Column(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth()
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = 16.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    when (selectedTab) {
                        SettingsTab.CUSTOMIZATION -> {
                            CustomizationLivePreviewCard(
                                settings = settings,
                                accentColor = accentColor,
                            )

                            // Pause Indicator Card
                            SettingsSectionCard(title = "Pause Indicator") {
                                SettingsToggleRow(
                                    title = "Enable Pause Indicator",
                                    subtitle = "Show visual progress during instrumental breaks",
                                    checked = settings.gapIndicatorEnabled,
                                    accentColor = accentColor,
                                    onCheckedChange = {
                                        onUpdateSettings(settings.copy(gapIndicatorEnabled = it))
                                    },
                                )

                                AnimatedVisibility(visible = settings.gapIndicatorEnabled) {
                                    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                                        HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                        // Style
                                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                            Text(
                                                text = "Indicator Style",
                                                fontSize = 14.sp,
                                                fontWeight = FontWeight.Medium,
                                                color = Color.White,
                                            )
                                            FlowRow(
                                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                                verticalArrangement = Arrangement.spacedBy(4.dp),
                                                modifier = Modifier.fillMaxWidth(),
                                            ) {
                                                for (style in GapIndicatorStyle.entries) {
                                                    FilterChip(
                                                        selected = settings.gapStyle == style,
                                                        onClick = {
                                                            onUpdateSettings(settings.copy(gapStyle = style))
                                                        },
                                                        label = { Text(style.label, fontSize = 13.sp) },
                                                        colors = settingsChipColors(accentColor),
                                                    )
                                                }
                                            }
                                        }

                                        HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                        // Direction
                                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                            Text(
                                                text = "Direction",
                                                fontSize = 14.sp,
                                                fontWeight = FontWeight.Medium,
                                                color = Color.White,
                                            )
                                            Row(
                                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                                modifier = Modifier.fillMaxWidth(),
                                            ) {
                                                for (dir in GapDirection.entries) {
                                                    FilterChip(
                                                        selected = settings.gapDirection == dir,
                                                        onClick = {
                                                            onUpdateSettings(settings.copy(gapDirection = dir))
                                                        },
                                                        label = { Text(dir.label, fontSize = 13.sp) },
                                                        colors = settingsChipColors(accentColor),
                                                    )
                                                }
                                            }
                                        }

                                        HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                        // Minimum Pause (Quick Chips + Slider)
                                        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                            Row(
                                                modifier = Modifier.fillMaxWidth(),
                                                horizontalArrangement = Arrangement.SpaceBetween,
                                                verticalAlignment = Alignment.CenterVertically,
                                            ) {
                                                Text(
                                                    text = "Minimum Pause",
                                                    fontSize = 14.sp,
                                                    fontWeight = FontWeight.Medium,
                                                    color = Color.White,
                                                )
                                                Text(
                                                    text = String.format(Locale.US, "%.1fs", settings.gapMinSec),
                                                    fontSize = 13.sp,
                                                    fontWeight = FontWeight.SemiBold,
                                                    color = accentColor,
                                                )
                                            }
                                            Text(
                                                text = "Shortest silence between lines before showing indicator",
                                                fontSize = 12.sp,
                                                color = Color.White.copy(alpha = 0.58f),
                                            )
                                            Row(
                                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                                modifier = Modifier.padding(top = 4.dp),
                                            ) {
                                                for (preset in listOf(2.0, 4.0, 7.0)) {
                                                    FilterChip(
                                                        selected = abs(settings.gapMinSec - preset) < 0.05,
                                                        onClick = {
                                                            onUpdateSettings(settings.copy(gapMinSec = preset))
                                                        },
                                                        label = { Text("${preset.toInt()}s", fontSize = 12.sp) },
                                                        colors = settingsChipColors(accentColor),
                                                    )
                                                }
                                            }
                                            Slider(
                                                value = settings.gapMinSec.toFloat().coerceIn(1.5f, 8.0f),
                                                onValueChange = { raw ->
                                                    val stepped = (round(raw.toDouble() * 2.0) / 2.0)
                                                        .coerceIn(AppSettings.MIN_GAP_SEC, 8.0)
                                                    onUpdateSettings(settings.copy(gapMinSec = stepped))
                                                },
                                                valueRange = 1.5f..8.0f,
                                                steps = 12,
                                                colors = SliderDefaults.colors(
                                                    thumbColor = accentColor,
                                                    activeTrackColor = accentColor,
                                                    inactiveTrackColor = Color.White.copy(alpha = 0.18f),
                                                ),
                                            )
                                            Row(
                                                modifier = Modifier.fillMaxWidth(),
                                                horizontalArrangement = Arrangement.SpaceBetween,
                                            ) {
                                                Text("1.5s", fontSize = 11.sp, color = Color.White.copy(alpha = 0.45f))
                                                Text("8.0s", fontSize = 11.sp, color = Color.White.copy(alpha = 0.45f))
                                            }
                                        }

                                        HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                        SettingsToggleRow(
                                            title = "Countdown Number",
                                            subtitle = "Show remaining seconds beside indicator (inside Ring)",
                                            checked = settings.gapShowCountdown,
                                            accentColor = accentColor,
                                            onCheckedChange = {
                                                onUpdateSettings(settings.copy(gapShowCountdown = it))
                                            },
                                        )

                                        HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                        SettingsToggleRow(
                                            title = "3-2-1 Cue",
                                            subtitle = "Bold countdown digits for the final 3 seconds",
                                            checked = settings.gapShowCue,
                                            accentColor = accentColor,
                                            onCheckedChange = {
                                                onUpdateSettings(settings.copy(gapShowCue = it))
                                            },
                                        )

                                        HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                        SettingsToggleRow(
                                            title = "Show During Intro",
                                            subtitle = "Display indicator before the first lyric line",
                                            checked = settings.gapShowIntro,
                                            accentColor = accentColor,
                                            onCheckedChange = {
                                                onUpdateSettings(settings.copy(gapShowIntro = it))
                                            },
                                        )

                                        HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                        SettingsToggleRow(
                                            title = "Warning Pulse (Last 1.5s)",
                                            subtitle = "Shift to warm amber and gently pulse right before singing",
                                            checked = settings.gapWarningPulse,
                                            accentColor = accentColor,
                                            onCheckedChange = {
                                                onUpdateSettings(settings.copy(gapWarningPulse = it))
                                            },
                                        )

                                        HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                        // Size & Alignment
                                        Row(
                                            modifier = Modifier.fillMaxWidth(),
                                            horizontalArrangement = Arrangement.SpaceBetween,
                                            verticalAlignment = Alignment.CenterVertically,
                                        ) {
                                            Text(
                                                text = "Size",
                                                fontSize = 14.sp,
                                                fontWeight = FontWeight.Medium,
                                                color = Color.White,
                                            )
                                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                                for (sz in GapSize.entries) {
                                                    FilterChip(
                                                        selected = settings.gapSize == sz,
                                                        onClick = {
                                                            onUpdateSettings(settings.copy(gapSize = sz))
                                                        },
                                                        label = { Text(sz.label, fontSize = 13.sp) },
                                                        colors = settingsChipColors(accentColor),
                                                    )
                                                }
                                            }
                                        }

                                        HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                        Row(
                                            modifier = Modifier.fillMaxWidth(),
                                            horizontalArrangement = Arrangement.SpaceBetween,
                                            verticalAlignment = Alignment.CenterVertically,
                                        ) {
                                            Text(
                                                text = "Indicator Alignment",
                                                fontSize = 14.sp,
                                                fontWeight = FontWeight.Medium,
                                                color = Color.White,
                                            )
                                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                                for (align in GapAlignment.entries) {
                                                    FilterChip(
                                                        selected = settings.gapAlignment == align,
                                                        onClick = {
                                                            onUpdateSettings(settings.copy(gapAlignment = align))
                                                        },
                                                        label = { Text(align.label, fontSize = 13.sp) },
                                                        colors = settingsChipColors(accentColor),
                                                    )
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            // Lyrics & Theme Card
                            SettingsSectionCard(title = "Lyrics & Theme") {
                                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Text(
                                        text = "Lyrics Font Size",
                                        fontSize = 14.sp,
                                        fontWeight = FontWeight.Medium,
                                        color = Color.White,
                                    )
                                    val fontOptions = listOf(
                                        "Small" to AppSettings.FONT_SCALE_SMALL,
                                        "Normal" to AppSettings.FONT_SCALE_NORMAL,
                                        "Large" to AppSettings.FONT_SCALE_LARGE,
                                    )
                                    Row(
                                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                                        modifier = Modifier.fillMaxWidth(),
                                    ) {
                                        for ((label, scale) in fontOptions) {
                                            val selected = abs(settings.fontScale - scale) < 0.05f
                                            FilterChip(
                                                selected = selected,
                                                onClick = { onUpdateSettings(settings.copy(fontScale = scale)) },
                                                label = { Text(label, fontSize = 13.sp) },
                                                colors = settingsChipColors(accentColor),
                                            )
                                        }
                                    }
                                }

                                HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                    Text(
                                        text = "Lyrics Alignment",
                                        fontSize = 14.sp,
                                        fontWeight = FontWeight.Medium,
                                        color = Color.White,
                                    )
                                    Text(
                                        text = "Default preserves duet left/right vocals",
                                        fontSize = 12.sp,
                                        color = Color.White.copy(alpha = 0.58f),
                                    )
                                    Row(
                                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                                        modifier = Modifier.fillMaxWidth(),
                                    ) {
                                        for (align in LyricsAlignment.entries) {
                                            FilterChip(
                                                selected = settings.lyricsAlignment == align,
                                                onClick = {
                                                    onUpdateSettings(settings.copy(lyricsAlignment = align))
                                                },
                                                label = { Text(align.label, fontSize = 13.sp) },
                                                colors = settingsChipColors(accentColor),
                                            )
                                        }
                                    }
                                }

                                HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Text(
                                        text = "Romanization",
                                        fontSize = 14.sp,
                                        fontWeight = FontWeight.Medium,
                                        color = Color.White,
                                    )
                                    Text(
                                        text = "Show Romaji, Korean & Pinyin for non-Latin lyrics",
                                        fontSize = 12.sp,
                                        color = Color.White.copy(alpha = 0.58f),
                                    )
                                    Row(
                                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                                        modifier = Modifier.fillMaxWidth(),
                                    ) {
                                        for (mode in RomanizationMode.entries) {
                                            FilterChip(
                                                selected = settings.romanizationMode == mode,
                                                onClick = {
                                                    onUpdateSettings(settings.copy(romanizationMode = mode))
                                                },
                                                label = { Text(mode.label, fontSize = 13.sp) },
                                                colors = settingsChipColors(accentColor),
                                            )
                                        }
                                    }
                                    Column(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .clip(RoundedCornerShape(8.dp))
                                            .background(Color.White.copy(alpha = 0.04f))
                                            .border(
                                                1.dp,
                                                Color.White.copy(alpha = 0.08f),
                                                RoundedCornerShape(8.dp),
                                            )
                                            .padding(horizontal = 10.dp, vertical = 8.dp),
                                        verticalArrangement = Arrangement.spacedBy(2.dp),
                                    ) {
                                        Text(
                                            text = when (settings.romanizationMode) {
                                                RomanizationMode.OFF, RomanizationMode.SUBTITLES ->
                                                    "Sample: 夜に駆ける  ·  사랑해"
                                                RomanizationMode.REPLACE ->
                                                    "Sample: yoru ni kakeru  ·  saranghae"
                                            },
                                            fontSize = 12.sp,
                                            fontWeight = FontWeight.SemiBold,
                                            color = Color.White.copy(alpha = 0.86f),
                                        )
                                        if (settings.romanizationMode == RomanizationMode.SUBTITLES) {
                                            Text(
                                                text = "yoru ni kakeru  ·  saranghae",
                                                fontSize = 11.sp,
                                                color = Color.White.copy(alpha = 0.52f),
                                            )
                                        }
                                    }
                                }

                                HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                SettingsToggleRow(
                                    title = "Show Background Vocals",
                                    subtitle = "Display secondary harmony and backing lines below lead lyrics",
                                    checked = settings.showBackgroundVocals,
                                    accentColor = accentColor,
                                    onCheckedChange = {
                                        onUpdateSettings(settings.copy(showBackgroundVocals = it))
                                    },
                                )

                                HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                // Accent Color Picker (Dynamic + 5 Swatches + Custom)
                                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Text(
                                        text = "Accent Color",
                                        fontSize = 14.sp,
                                        fontWeight = FontWeight.Medium,
                                        color = Color.White,
                                    )
                                    Text(
                                        text = "Album-reactive dynamic color, fixed swatch, or custom hex",
                                        fontSize = 12.sp,
                                        color = Color.White.copy(alpha = 0.58f),
                                    )
                                    FlowRow(
                                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                                        verticalArrangement = Arrangement.spacedBy(8.dp),
                                        modifier = Modifier.fillMaxWidth(),
                                    ) {
                                        FilterChip(
                                            selected = settings.accentPreset == AccentPreset.DYNAMIC,
                                            onClick = {
                                                onUpdateSettings(settings.copy(accentPreset = AccentPreset.DYNAMIC))
                                            },
                                            label = { Text("Dynamic", fontSize = 12.sp) },
                                            colors = settingsChipColors(accentColor),
                                        )
                                        for (swatch in AccentPreset.FIXED_SWATCHES) {
                                            val swatchColor = Color(swatch.colorLong ?: 0xFF38BDF8)
                                            val active = settings.accentPreset == swatch
                                            Box(
                                                modifier = Modifier
                                                    .padding(top = 6.dp)
                                                    .size(28.dp)
                                                    .clip(CircleShape)
                                                    .background(swatchColor)
                                                    .border(
                                                        width = if (active) 2.5.dp else 1.dp,
                                                        color = if (active) Color.White else Color.White.copy(alpha = 0.25f),
                                                        shape = CircleShape,
                                                    )
                                                    .clickable {
                                                        onUpdateSettings(settings.copy(accentPreset = swatch))
                                                    },
                                            )
                                        }
                                        FilterChip(
                                            selected = settings.accentPreset == AccentPreset.CUSTOM,
                                            onClick = {
                                                onUpdateSettings(settings.copy(accentPreset = AccentPreset.CUSTOM))
                                            },
                                            label = { Text("Custom", fontSize = 12.sp) },
                                            colors = settingsChipColors(accentColor),
                                        )
                                    }

                                    if (settings.accentPreset == AccentPreset.CUSTOM) {
                                        val parsedPreview = parseAccentHexOrNull(customHexInput)
                                            ?: parseAccentHexOrNull(settings.customAccentHex)
                                            ?: Color(0xFF7C5CFF)
                                        val isValid = parseAccentHexOrNull(customHexInput) != null
                                        Row(
                                            modifier = Modifier.fillMaxWidth(),
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                                        ) {
                                            Box(
                                                modifier = Modifier
                                                    .size(28.dp)
                                                    .clip(CircleShape)
                                                    .background(parsedPreview)
                                                    .border(1.dp, Color.White.copy(alpha = 0.4f), CircleShape),
                                            )
                                            OutlinedTextField(
                                                value = customHexInput,
                                                onValueChange = { raw ->
                                                    val filtered = raw
                                                        .filter { it == '#' || it.isDigit() || it.lowercaseChar() in 'a'..'f' }
                                                        .take(7)
                                                    customHexInput = filtered
                                                    normalizeAccentHex(filtered)?.let { norm ->
                                                        onUpdateSettings(
                                                            settings.copy(
                                                                accentPreset = AccentPreset.CUSTOM,
                                                                customAccentHex = norm,
                                                            )
                                                        )
                                                    }
                                                },
                                                label = { Text("Hex (#RRGGBB)") },
                                                singleLine = true,
                                                isError = !isValid && customHexInput.isNotEmpty(),
                                                colors = OutlinedTextFieldDefaults.colors(
                                                    focusedTextColor = Color.White,
                                                    unfocusedTextColor = Color.White,
                                                    cursorColor = accentColor,
                                                    focusedBorderColor = accentColor,
                                                    unfocusedBorderColor = Color.White.copy(alpha = 0.24f),
                                                    focusedLabelColor = accentColor,
                                                    unfocusedLabelColor = Color.White.copy(alpha = 0.65f),
                                                ),
                                                modifier = Modifier.weight(1f),
                                            )
                                        }
                                    }
                                }

                                HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                SettingsToggleRow(
                                    title = "Reduce Motion",
                                    subtitle = "Disable wave bounce, warning pulse & long transitions",
                                    checked = settings.reduceMotion,
                                    accentColor = accentColor,
                                    onCheckedChange = {
                                        onUpdateSettings(settings.copy(reduceMotion = it))
                                    },
                                )
                            }
                        }

                        SettingsTab.GENERAL -> {
                            // Playback & Recognition
                            SettingsSectionCard(title = "Playback & Recognition") {
                                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Text(
                                        text = "Default Capture Source",
                                        fontSize = 14.sp,
                                        fontWeight = FontWeight.Medium,
                                        color = Color.White,
                                    )
                                    val canUseInternal = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q
                                    Row(
                                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                                        modifier = Modifier.fillMaxWidth(),
                                    ) {
                                        FilterChip(
                                            selected = settings.defaultSource == CaptureSource.MIC,
                                            onClick = {
                                                onUpdateSettings(settings.copy(defaultSource = CaptureSource.MIC))
                                            },
                                            label = { Text("Microphone", fontSize = 13.sp) },
                                            colors = settingsChipColors(accentColor),
                                        )
                                        FilterChip(
                                            selected = settings.defaultSource == CaptureSource.INTERNAL_AUDIO,
                                            enabled = canUseInternal,
                                            onClick = {
                                                onUpdateSettings(settings.copy(defaultSource = CaptureSource.INTERNAL_AUDIO))
                                            },
                                            label = { Text("Internal Audio", fontSize = 13.sp) },
                                            colors = settingsChipColors(accentColor),
                                        )
                                    }
                                }

                                HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                SettingsToggleRow(
                                    title = "Auto-Sync Default",
                                    subtitle = "Start with continuous background re-sync enabled",
                                    checked = settings.autoSyncDefault,
                                    accentColor = accentColor,
                                    onCheckedChange = {
                                        onUpdateSettings(settings.copy(autoSyncDefault = it))
                                    },
                                )

                                HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Text(
                                        text = "Preferred Lyrics Provider",
                                        fontSize = 14.sp,
                                        fontWeight = FontWeight.Medium,
                                        color = Color.White,
                                    )
                                    Text(
                                        text = "Try this source first on new tracks, falling back to Auto if unavailable",
                                        fontSize = 12.sp,
                                        color = Color.White.copy(alpha = 0.58f),
                                    )
                                    val providerOptions: List<Pair<String, FfiLyricsSource?>> = listOf(
                                        "Auto (Best)" to null,
                                        "Spicy Lyrics" to FfiLyricsSource.SPICY_LYRICS,
                                        "AMLL" to FfiLyricsSource.AMLL,
                                        "NetEase" to FfiLyricsSource.NET_EASE,
                                        "LRCLIB" to FfiLyricsSource.LRC_LIB,
                                    )
                                    FlowRow(
                                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                                        verticalArrangement = Arrangement.spacedBy(4.dp),
                                        modifier = Modifier.fillMaxWidth(),
                                    ) {
                                        for ((label, provider) in providerOptions) {
                                            FilterChip(
                                                selected = settings.preferredLyricsSource == provider,
                                                onClick = {
                                                    onUpdateSettings(settings.copy(preferredLyricsSource = provider))
                                                },
                                                label = { Text(label, fontSize = 12.sp) },
                                                colors = settingsChipColors(accentColor),
                                            )
                                        }
                                    }
                                }
                            }

                            // Storage & App Updates
                            SettingsSectionCard(title = "Storage & App Updates") {
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Column(modifier = Modifier.weight(1f)) {
                                        Text(
                                            text = "Lyrics Cache",
                                            fontSize = 14.sp,
                                            fontWeight = FontWeight.Medium,
                                            color = Color.White,
                                        )
                                        val countText = if (lyricsCacheCount == 1) {
                                            "1 cached file"
                                        } else {
                                            "$lyricsCacheCount cached files"
                                        }
                                        Text(
                                            text = countText,
                                            fontSize = 12.sp,
                                            color = Color.White.copy(alpha = 0.60f),
                                        )
                                    }
                                    OutlinedButton(
                                        onClick = onClearLyricsCache,
                                        enabled = lyricsCacheCount > 0,
                                    ) {
                                        Icon(
                                            imageVector = Icons.Default.DeleteOutline,
                                            contentDescription = null,
                                            modifier = Modifier.size(16.dp),
                                        )
                                        Spacer(modifier = Modifier.width(6.dp))
                                        Text("Clear")
                                    }
                                }

                                HorizontalDivider(color = Color.White.copy(alpha = 0.08f))

                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Column(
                                        modifier = Modifier
                                            .weight(1f)
                                            .padding(end = 12.dp),
                                    ) {
                                        Text(
                                            text = "Current version: v${BuildConfig.VERSION_NAME}",
                                            fontSize = 14.sp,
                                            fontWeight = FontWeight.Medium,
                                            color = Color.White,
                                        )
                                        val subtitle = when (updateState) {
                                            UpdateState.Idle -> "Updates fetched from GitHub Releases"
                                            UpdateState.Checking -> "Checking GitHub Releases…"
                                            UpdateState.UpToDate -> "You are on the latest version"
                                            is UpdateState.Available -> "v${updateState.release.version} is available"
                                            is UpdateState.Downloading -> {
                                                val pct = updateState.progress?.let { "${(it * 100f).toInt()}%" } ?: ""
                                                "Downloading v${updateState.release.version}… $pct".trim()
                                            }
                                            is UpdateState.ReadyToInstall -> "v${updateState.release.version} downloaded"
                                            is UpdateState.Error -> updateState.message
                                        }
                                        Text(
                                            text = subtitle,
                                            fontSize = 12.sp,
                                            color = if (updateState is UpdateState.Error) {
                                                Color(0xFFFCA5A5)
                                            } else {
                                                Color.White.copy(alpha = 0.60f)
                                            },
                                        )
                                    }

                                    when (updateState) {
                                        is UpdateState.Available -> {
                                            Button(
                                                onClick = onDownloadUpdate,
                                                colors = ButtonDefaults.buttonColors(
                                                    containerColor = accentColor,
                                                    contentColor = Color(0xFF070A10),
                                                ),
                                            ) {
                                                Text("Update", fontWeight = FontWeight.Bold)
                                            }
                                        }
                                        is UpdateState.ReadyToInstall -> {
                                            Button(
                                                onClick = { onInstallApk(updateState.apkFile) },
                                                colors = ButtonDefaults.buttonColors(
                                                    containerColor = accentColor,
                                                    contentColor = Color(0xFF070A10),
                                                ),
                                            ) {
                                                Text("Install", fontWeight = FontWeight.Bold)
                                            }
                                        }
                                        is UpdateState.Checking, is UpdateState.Downloading -> {
                                            OutlinedButton(onClick = {}, enabled = false) {
                                                Text("Working…")
                                            }
                                        }
                                        else -> {
                                            OutlinedButton(onClick = onCheckForUpdates) {
                                                Text("Check")
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        SettingsTab.KEYS -> {
                            SettingsSectionCard(
                                title = "Lyrics & Metadata Keys",
                                subtitle = "Optional: add Spotify Client Credentials + Spicy Lyrics API key for ISRC→Spotify ID resolution and TTML syllable lyrics. Shazam, NetEase, and LRCLIB work without keys.",
                            ) {
                                val fieldColors = OutlinedTextFieldDefaults.colors(
                                    focusedTextColor = Color.White,
                                    unfocusedTextColor = Color.White,
                                    cursorColor = accentColor,
                                    focusedBorderColor = accentColor,
                                    unfocusedBorderColor = Color.White.copy(alpha = 0.24f),
                                    focusedLabelColor = accentColor,
                                    unfocusedLabelColor = Color.White.copy(alpha = 0.65f),
                                )

                                OutlinedTextField(
                                    value = spotifyId,
                                    onValueChange = {
                                        spotifyId = it
                                        keysSavedNotice = false
                                    },
                                    label = { Text("Spotify Client ID") },
                                    singleLine = true,
                                    colors = fieldColors,
                                    modifier = Modifier.fillMaxWidth(),
                                )

                                OutlinedTextField(
                                    value = spotifySecret,
                                    onValueChange = {
                                        spotifySecret = it
                                        keysSavedNotice = false
                                    },
                                    label = { Text("Spotify Client Secret") },
                                    singleLine = true,
                                    visualTransformation = if (showSpotifySecret) {
                                        VisualTransformation.None
                                    } else {
                                        PasswordVisualTransformation()
                                    },
                                    trailingIcon = {
                                        IconButton(onClick = { showSpotifySecret = !showSpotifySecret }) {
                                            Icon(
                                                imageVector = if (showSpotifySecret) Icons.Default.VisibilityOff else Icons.Default.Visibility,
                                                contentDescription = if (showSpotifySecret) "Hide secret" else "Show secret",
                                                tint = Color.White.copy(alpha = 0.7f),
                                            )
                                        }
                                    },
                                    colors = fieldColors,
                                    modifier = Modifier.fillMaxWidth(),
                                )

                                OutlinedTextField(
                                    value = spicyKey,
                                    onValueChange = {
                                        spicyKey = it
                                        keysSavedNotice = false
                                    },
                                    label = { Text("Spicy Lyrics API Key") },
                                    singleLine = true,
                                    visualTransformation = if (showSpicyKey) {
                                        VisualTransformation.None
                                    } else {
                                        PasswordVisualTransformation()
                                    },
                                    trailingIcon = {
                                        IconButton(onClick = { showSpicyKey = !showSpicyKey }) {
                                            Icon(
                                                imageVector = if (showSpicyKey) Icons.Default.VisibilityOff else Icons.Default.Visibility,
                                                contentDescription = if (showSpicyKey) "Hide key" else "Show key",
                                                tint = Color.White.copy(alpha = 0.7f),
                                            )
                                        }
                                    },
                                    colors = fieldColors,
                                    modifier = Modifier.fillMaxWidth(),
                                )

                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Text(
                                        text = if (keysSavedNotice) "Credentials saved" else "",
                                        fontSize = 12.sp,
                                        color = Color(0xFF4ADE80),
                                    )
                                    Button(
                                        onClick = {
                                            onSaveCredentials(
                                                Credentials(
                                                    spotifyClientId = spotifyId,
                                                    spotifyClientSecret = spotifySecret,
                                                    spicyLyricsApiKey = spicyKey,
                                                )
                                            )
                                            keysSavedNotice = true
                                        },
                                        colors = ButtonDefaults.buttonColors(
                                            containerColor = accentColor,
                                            contentColor = Color(0xFF070A10),
                                        ),
                                    ) {
                                        Text("Save", fontWeight = FontWeight.Bold)
                                    }
                                }
                            }
                        }
                    }

                    Spacer(modifier = Modifier.height(20.dp))
                }
            }
        }
    }
}

@Composable
private fun SettingsSectionCard(
    title: String,
    subtitle: String? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(Color(0xFF141824).copy(alpha = 0.82f))
            .border(1.dp, Color.White.copy(alpha = 0.09f), RoundedCornerShape(14.dp))
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            text = title,
            fontSize = 16.sp,
            fontWeight = FontWeight.Bold,
            color = Color.White,
        )
        if (subtitle != null) {
            Text(
                text = subtitle,
                fontSize = 12.sp,
                color = Color.White.copy(alpha = 0.62f),
            )
        }
        content()
    }
}

@Composable
private fun SettingsToggleRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    accentColor: Color,
    onCheckedChange: (Boolean) -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(
            modifier = Modifier
                .weight(1f)
                .padding(end = 12.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = title,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium,
                color = Color.White,
            )
            Text(
                text = subtitle,
                fontSize = 12.sp,
                color = Color.White.copy(alpha = 0.58f),
            )
        }
        Switch(
            checked = checked,
            onCheckedChange = onCheckedChange,
            colors = SwitchDefaults.colors(
                checkedThumbColor = Color(0xFF070A10),
                checkedTrackColor = accentColor,
                uncheckedThumbColor = Color.White.copy(alpha = 0.8f),
                uncheckedTrackColor = Color.White.copy(alpha = 0.16f),
                uncheckedBorderColor = Color.White.copy(alpha = 0.25f),
            ),
        )
    }
}

@Composable
private fun settingsChipColors(accentColor: Color) = FilterChipDefaults.filterChipColors(
    labelColor = Color.White.copy(alpha = 0.85f),
    selectedLabelColor = Color.White,
    selectedContainerColor = accentColor.copy(alpha = 0.30f),
    disabledLabelColor = Color.White.copy(alpha = 0.35f),
)
