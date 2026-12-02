use gpui::{
    div, prelude::*, px, relative, rgb, rgba, Context, FontWeight, MouseButton, Rgba, SharedString,
};
use luckymatch_core::LyricsSource;

use crate::app_view::{pill_button, source_label, LuckyMatchView};
use crate::audio_capture::CaptureSource;
use crate::backend::UpdateState;
use crate::gap_indicator::render_customization_preview;
use crate::settings::{
    open_folder_in_file_manager, parse_hex_rgb, writable_config_path, AccentPreset,
    FONT_SCALE_LARGE, FONT_SCALE_NORMAL, FONT_SCALE_SMALL, FULL_OPACITY_MAX, FULL_OPACITY_MIN,
    GAP_MIN_SEC_MAX, GAP_MIN_SEC_MIN, GapAlignment, GapDirection, GapIndicatorStyle, GapSize,
    LyricsAlignment, RomanizationMode, OVERLAY_OPACITY_MAX, OVERLAY_OPACITY_MIN,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Customization,
    General,
    Keys,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsField {
    SpotifyClientId,
    SpotifyClientSecret,
    SpicyLyricsApiKey,
    CustomAccentHex,
}

impl SettingsField {
    pub fn next(self) -> Self {
        match self {
            SettingsField::SpotifyClientId => SettingsField::SpotifyClientSecret,
            SettingsField::SpotifyClientSecret => SettingsField::SpicyLyricsApiKey,
            SettingsField::SpicyLyricsApiKey => SettingsField::SpotifyClientId,
            SettingsField::CustomAccentHex => SettingsField::CustomAccentHex,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            SettingsField::SpotifyClientId => SettingsField::SpicyLyricsApiKey,
            SettingsField::SpotifyClientSecret => SettingsField::SpotifyClientId,
            SettingsField::SpicyLyricsApiKey => SettingsField::SpotifyClientSecret,
            SettingsField::CustomAccentHex => SettingsField::CustomAccentHex,
        }
    }
}

pub fn sanitize_clipboard_text(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_control()).collect()
}

pub fn mask_secret(value: &str) -> String {
    let count = value.chars().count();
    if count == 0 {
        return String::new();
    }
    "•".repeat(count.min(32))
}

impl LuckyMatchView {
    pub(crate) fn render_settings_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let accent_bg = self.accent_color(0.26);
        let accent_border = self.accent_color(0.80);
        let accent_solid = self.accent_color(0.92);

        div()
            .id("settings-backdrop")
            .absolute()
            .top(px(38.0))
            .left_0()
            .right_0()
            .bottom_0()
            .bg(rgba(0x090c12fa))
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.focused_field.is_some() {
                        this.focused_field = None;
                        cx.notify();
                    }
                }),
            )
            // Header bar
            .child(
                div()
                    .w_full()
                    .px_5()
                    .py_3()
                    .border_b_1()
                    .border_color(rgba(0xffffff14))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xffffff))
                                    .child("Settings"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgba(0xffffff66))
                                    .child("Changes save automatically • Esc to close"),
                            ),
                    )
                    .child(pill_button(
                        "settings-close-btn",
                        "Done",
                        true,
                        accent_bg,
                        accent_border,
                        cx.listener(|this, _, _, cx| {
                            this.close_settings();
                            cx.notify();
                        }),
                    )),
            )
            // 3-tab strip
            .child(
                div()
                    .w_full()
                    .px_5()
                    .py_2p5()
                    .border_b_1()
                    .border_color(rgba(0xffffff10))
                    .flex()
                    .items_center()
                    .gap_2()
                    .children([
                        (SettingsTab::Customization, "tab-customization", "Customization"),
                        (SettingsTab::General, "tab-general", "General"),
                        (SettingsTab::Keys, "tab-keys", "Keys"),
                    ]
                    .into_iter()
                    .map(|(tab, id, label)| {
                        let active = self.active_settings_tab == tab;
                        pill_button(
                            id,
                            label,
                            active,
                            accent_bg,
                            accent_border,
                            cx.listener(move |this, _, _, cx| {
                                this.active_settings_tab = tab;
                                this.focused_field = None;
                                cx.notify();
                            }),
                        )
                    })),
            )
            // Scrollable tab content body
            .child(
                div()
                    .id("settings-scroll-body")
                    .flex_1()
                    .w_full()
                    .overflow_y_scroll()
                    .px_5()
                    .py_4()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .map(|body| match self.active_settings_tab {
                        SettingsTab::Customization => {
                            self.populate_customization_tab(body, accent_bg, accent_border, accent_solid, cx)
                        }
                        SettingsTab::General => {
                            self.populate_general_tab(body, accent_bg, accent_border, cx)
                        }
                        SettingsTab::Keys => {
                            self.populate_keys_tab(body, accent_border, accent_solid, cx)
                        }
                    }),
            )
    }

    fn populate_customization_tab(
        &self,
        body: gpui::Stateful<gpui::Div>,
        accent_bg: Rgba,
        accent_border: Rgba,
        accent_solid: Rgba,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let s = &self.settings;

        body
            // Card 1: Live Mini-Preview
            .child(
                section_card("Live Preview")
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgba(0xffffff66))
                                    .child("Preview updates live as you customize"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(pill_button(
                                        "preview-toggle-play",
                                        if self.preview_playing { "Pause" } else { "Play" },
                                        false,
                                        accent_bg,
                                        accent_border,
                                        cx.listener(|this, _, _, cx| {
                                            this.preview_playing = !this.preview_playing;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(pill_button(
                                        "preview-replay",
                                        "Replay",
                                        false,
                                        accent_bg,
                                        accent_border,
                                        cx.listener(|this, _, _, cx| {
                                            this.preview_time_sec = 0.0;
                                            this.preview_playing = true;
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .child(render_customization_preview(
                        &self.settings,
                        self.preview_time_sec,
                        accent_solid,
                    )),
            )
            // Card 2: Pause Indicator
            .child(
                section_card("Pause Indicator").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(self.render_toggle_row(
                            "toggle-gap-enabled",
                            "Enable Pause Indicator",
                            "Show visual progress during instrumental breaks",
                            s.gap_indicator_enabled,
                            accent_bg,
                            accent_border,
                            cx.listener(|this, _, window, cx| {
                                this.update_settings(window, |cfg| {
                                    cfg.gap_indicator_enabled = !cfg.gap_indicator_enabled;
                                });
                                cx.notify();
                            }),
                        ))
                        .when(s.gap_indicator_enabled, |col| {
                            col
                                // Style
                                .child(
                                    setting_row("Indicator Style", "Visual animation during silence")
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .children([
                                                    (GapIndicatorStyle::Dots, "gap-style-dots", "Dots"),
                                                    (GapIndicatorStyle::Wave, "gap-style-wave", "Wave"),
                                                    (GapIndicatorStyle::Ring, "gap-style-ring", "Ring"),
                                                    (GapIndicatorStyle::Bar, "gap-style-bar", "Bar"),
                                                ]
                                                .into_iter()
                                                .map(|(style, id, label)| {
                                                    pill_button(
                                                        id,
                                                        label,
                                                        s.gap_style == style,
                                                        accent_bg,
                                                        accent_border,
                                                        cx.listener(move |this, _, window, cx| {
                                                            this.update_settings(window, |cfg| {
                                                                cfg.gap_style = style;
                                                            });
                                                            cx.notify();
                                                        }),
                                                    )
                                                })),
                                        ),
                                )
                                // Direction
                                .child(
                                    setting_row("Direction", "Fill toward next line or drain down")
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(pill_button(
                                                    "gap-dir-fill",
                                                    "Fills up",
                                                    s.gap_direction == GapDirection::Fill,
                                                    accent_bg,
                                                    accent_border,
                                                    cx.listener(|this, _, window, cx| {
                                                        this.update_settings(window, |cfg| {
                                                            cfg.gap_direction = GapDirection::Fill;
                                                        });
                                                        cx.notify();
                                                    }),
                                                ))
                                                .child(pill_button(
                                                    "gap-dir-empty",
                                                    "Empties",
                                                    s.gap_direction == GapDirection::Empty,
                                                    accent_bg,
                                                    accent_border,
                                                    cx.listener(|this, _, window, cx| {
                                                        this.update_settings(window, |cfg| {
                                                            cfg.gap_direction = GapDirection::Empty;
                                                        });
                                                        cx.notify();
                                                    }),
                                                )),
                                        ),
                                )
                                // Minimum Pause
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1p5()
                                        .child(
                                            setting_row(
                                                "Minimum Pause",
                                                "Shortest silence before showing indicator",
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .child(pill_button(
                                                        "opt-gap-minus",
                                                        "-0.5s",
                                                        false,
                                                        accent_bg,
                                                        accent_border,
                                                        cx.listener(|this, _, window, cx| {
                                                            this.update_settings(window, |cfg| {
                                                                cfg.gap_min_sec = (cfg.gap_min_sec
                                                                    - 0.5)
                                                                    .clamp(
                                                                        GAP_MIN_SEC_MIN,
                                                                        GAP_MIN_SEC_MAX,
                                                                    );
                                                            });
                                                            cx.notify();
                                                        }),
                                                    ))
                                                    .child(
                                                        div()
                                                            .w(px(42.0))
                                                            .text_center()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(rgb(0xffffff))
                                                            .child(format!("{:.1}s", s.gap_min_sec)),
                                                    )
                                                    .child(pill_button(
                                                        "opt-gap-plus",
                                                        "+0.5s",
                                                        false,
                                                        accent_bg,
                                                        accent_border,
                                                        cx.listener(|this, _, window, cx| {
                                                            this.update_settings(window, |cfg| {
                                                                cfg.gap_min_sec = (cfg.gap_min_sec
                                                                    + 0.5)
                                                                    .clamp(
                                                                        GAP_MIN_SEC_MIN,
                                                                        GAP_MIN_SEC_MAX,
                                                                    );
                                                            });
                                                            cx.notify();
                                                        }),
                                                    )),
                                            ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .children([
                                                    (2.0, "gap-min-2", "2s"),
                                                    (4.0, "gap-min-4", "4s"),
                                                    (7.0, "gap-min-7", "7s"),
                                                ]
                                                .into_iter()
                                                .map(|(val, id, label)| {
                                                    pill_button(
                                                        id,
                                                        label,
                                                        (s.gap_min_sec - val).abs() < 0.05,
                                                        accent_bg,
                                                        accent_border,
                                                        cx.listener(move |this, _, window, cx| {
                                                            this.update_settings(window, |cfg| {
                                                                cfg.gap_min_sec = val;
                                                            });
                                                            cx.notify();
                                                        }),
                                                    )
                                                })),
                                        ),
                                )
                                // Toggles
                                .child(self.render_toggle_row(
                                    "toggle-gap-countdown",
                                    "Countdown Number",
                                    "Show remaining seconds beside indicator (inside Ring)",
                                    s.gap_show_countdown,
                                    accent_bg,
                                    accent_border,
                                    cx.listener(|this, _, window, cx| {
                                        this.update_settings(window, |cfg| {
                                            cfg.gap_show_countdown = !cfg.gap_show_countdown;
                                        });
                                        cx.notify();
                                    }),
                                ))
                                .child(self.render_toggle_row(
                                    "toggle-gap-cue",
                                    "3-2-1 Cue",
                                    "Bold countdown digits for the final 3 seconds",
                                    s.gap_show_cue,
                                    accent_bg,
                                    accent_border,
                                    cx.listener(|this, _, window, cx| {
                                        this.update_settings(window, |cfg| {
                                            cfg.gap_show_cue = !cfg.gap_show_cue;
                                        });
                                        cx.notify();
                                    }),
                                ))
                                .child(self.render_toggle_row(
                                    "toggle-gap-intro",
                                    "Show During Intro",
                                    "Display indicator before the first lyric line",
                                    s.gap_show_intro,
                                    accent_bg,
                                    accent_border,
                                    cx.listener(|this, _, window, cx| {
                                        this.update_settings(window, |cfg| {
                                            cfg.gap_show_intro = !cfg.gap_show_intro;
                                        });
                                        cx.notify();
                                    }),
                                ))
                                .child(self.render_toggle_row(
                                    "toggle-gap-warn",
                                    "Warning Pulse (Last 1.5s)",
                                    "Shift to warm amber and gently pulse right before singing",
                                    s.gap_warning_pulse,
                                    accent_bg,
                                    accent_border,
                                    cx.listener(|this, _, window, cx| {
                                        this.update_settings(window, |cfg| {
                                            cfg.gap_warning_pulse = !cfg.gap_warning_pulse;
                                        });
                                        cx.notify();
                                    }),
                                ))
                                // Size
                                .child(
                                    setting_row("Size", "Scale of the pause indicator")
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .children([
                                                    (GapSize::Small, "gap-size-s", "S"),
                                                    (GapSize::Medium, "gap-size-m", "M"),
                                                    (GapSize::Large, "gap-size-l", "L"),
                                                ]
                                                .into_iter()
                                                .map(|(sz, id, label)| {
                                                    pill_button(
                                                        id,
                                                        label,
                                                        s.gap_size == sz,
                                                        accent_bg,
                                                        accent_border,
                                                        cx.listener(move |this, _, window, cx| {
                                                            this.update_settings(window, |cfg| {
                                                                cfg.gap_size = sz;
                                                            });
                                                            cx.notify();
                                                        }),
                                                    )
                                                })),
                                        ),
                                )
                                // Alignment
                                .child(
                                    setting_row("Indicator Alignment", "Horizontal position of pause row")
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(pill_button(
                                                    "gap-align-left",
                                                    "Left",
                                                    s.gap_alignment == GapAlignment::Left,
                                                    accent_bg,
                                                    accent_border,
                                                    cx.listener(|this, _, window, cx| {
                                                        this.update_settings(window, |cfg| {
                                                            cfg.gap_alignment = GapAlignment::Left;
                                                        });
                                                        cx.notify();
                                                    }),
                                                ))
                                                .child(pill_button(
                                                    "gap-align-center",
                                                    "Center",
                                                    s.gap_alignment == GapAlignment::Center,
                                                    accent_bg,
                                                    accent_border,
                                                    cx.listener(|this, _, window, cx| {
                                                        this.update_settings(window, |cfg| {
                                                            cfg.gap_alignment =
                                                                GapAlignment::Center;
                                                        });
                                                        cx.notify();
                                                    }),
                                                )),
                                        ),
                                )
                        }),
                ),
            )
            // Card 3: Lyrics & Theme
            .child(
                section_card("Lyrics & Theme").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            setting_row(
                                "Lyrics Font Size",
                                format!("Current scale: {:.2}×", s.font_scale),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(pill_button(
                                        "opt-font-small",
                                        "Small",
                                        (s.font_scale - FONT_SCALE_SMALL).abs() < 0.04,
                                        accent_bg,
                                        accent_border,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_settings(window, |cfg| {
                                                cfg.font_scale = FONT_SCALE_SMALL;
                                            });
                                            cx.notify();
                                        }),
                                    ))
                                    .child(pill_button(
                                        "opt-font-normal",
                                        "Normal",
                                        (s.font_scale - FONT_SCALE_NORMAL).abs() < 0.04,
                                        accent_bg,
                                        accent_border,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_settings(window, |cfg| {
                                                cfg.font_scale = FONT_SCALE_NORMAL;
                                            });
                                            cx.notify();
                                        }),
                                    ))
                                    .child(pill_button(
                                        "opt-font-large",
                                        "Large",
                                        (s.font_scale - FONT_SCALE_LARGE).abs() < 0.04,
                                        accent_bg,
                                        accent_border,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_settings(window, |cfg| {
                                                cfg.font_scale = FONT_SCALE_LARGE;
                                            });
                                            cx.notify();
                                        }),
                                    )),
                            ),
                        )
                        .child(
                            setting_row(
                                "Lyrics Alignment",
                                "Default keeps duet left/right vocals",
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(pill_button(
                                        "lyrics-align-default",
                                        "Default (Duets)",
                                        s.lyrics_alignment == LyricsAlignment::Default,
                                        accent_bg,
                                        accent_border,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_settings(window, |cfg| {
                                                cfg.lyrics_alignment = LyricsAlignment::Default;
                                            });
                                            cx.notify();
                                        }),
                                    ))
                                    .child(pill_button(
                                        "lyrics-align-center",
                                        "Center",
                                        s.lyrics_alignment == LyricsAlignment::Center,
                                        accent_bg,
                                        accent_border,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_settings(window, |cfg| {
                                                cfg.lyrics_alignment = LyricsAlignment::Center;
                                            });
                                            cx.notify();
                                        }),
                                    )),
                            ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    setting_row(
                                        "Romanization",
                                        "Show Romaji, Korean & Pinyin for non-Latin lyrics",
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .children([
                                                (RomanizationMode::Off, "roman-mode-off", "Off"),
                                                (
                                                    RomanizationMode::Subtitles,
                                                    "roman-mode-subtitles",
                                                    "Subtitles",
                                                ),
                                                (
                                                    RomanizationMode::Replace,
                                                    "roman-mode-replace",
                                                    "Replace",
                                                ),
                                            ]
                                            .into_iter()
                                            .map(|(mode, id, label)| {
                                                pill_button(
                                                    id,
                                                    label,
                                                    s.romanization_mode == mode,
                                                    accent_bg,
                                                    accent_border,
                                                    cx.listener(move |this, _, window, cx| {
                                                        this.update_settings(window, |cfg| {
                                                            cfg.romanization_mode = mode;
                                                        });
                                                        cx.notify();
                                                    }),
                                                )
                                            })),
                                    ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded_md()
                                        .bg(rgba(0xffffff08))
                                        .border_1()
                                        .border_color(rgba(0xffffff10))
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgba(0xffffffd8))
                                                .child(match s.romanization_mode {
                                                    RomanizationMode::Off => "Sample: 夜に駆ける  ·  사랑해",
                                                    RomanizationMode::Subtitles => "Sample: 夜に駆ける  ·  사랑해",
                                                    RomanizationMode::Replace => {
                                                        "Sample: yoru ni kakeru  ·  saranghae"
                                                    }
                                                }),
                                        )
                                        .when(
                                            s.romanization_mode == RomanizationMode::Subtitles,
                                            |d| {
                                                d.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgba(0xffffff7a))
                                                        .child("yoru ni kakeru  ·  saranghae"),
                                                )
                                            },
                                        ),
                                ),
                        )
                        .child(self.render_toggle_row(
                            "toggle-bg-vocals",
                            "Show Background Vocals",
                            "Display secondary harmonies under lead lines",
                            s.show_background_vocals,
                            accent_bg,
                            accent_border,
                            cx.listener(|this, _, window, cx| {
                                this.update_settings(window, |cfg| {
                                    cfg.show_background_vocals = !cfg.show_background_vocals;
                                });
                                cx.notify();
                            }),
                        ))
                        // Accent Color Picker (Dynamic + 5 Swatches + Custom Hex)
                        .child(self.render_accent_picker(accent_bg, accent_border, cx))
                        .child(self.render_toggle_row(
                            "toggle-reduce-motion",
                            "Reduce Motion",
                            "Disable wave bounce, warning pulse & long transitions",
                            s.reduce_motion,
                            accent_bg,
                            accent_border,
                            cx.listener(|this, _, window, cx| {
                                this.update_settings(window, |cfg| {
                                    cfg.reduce_motion = !cfg.reduce_motion;
                                });
                                cx.notify();
                            }),
                        )),
                ),
            )
            // Card 4: Overlay Window
            .child(
                section_card("Overlay Window").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(self.render_opacity_control(
                            "overlay-opacity",
                            "Overlay Opacity",
                            s.overlay_opacity,
                            OVERLAY_OPACITY_MIN,
                            OVERLAY_OPACITY_MAX,
                            &[0.50, 0.70, 0.85, 1.0],
                            true,
                            accent_bg,
                            accent_border,
                            accent_solid,
                            cx,
                        ))
                        .child(self.render_opacity_control(
                            "full-opacity",
                            "Full Window Opacity",
                            s.full_opacity,
                            FULL_OPACITY_MIN,
                            FULL_OPACITY_MAX,
                            &[0.70, 0.85, 0.95, 1.0],
                            false,
                            accent_bg,
                            accent_border,
                            accent_solid,
                            cx,
                        ))
                        .child(
                            setting_row("Overlay Previous Lines", "Lines shown above active lyric")
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .children((0usize..=2).map(|n| {
                                            let active = s.overlay_prev_lines == n;
                                            let id: &'static str = match n {
                                                0 => "opt-prev-0",
                                                1 => "opt-prev-1",
                                                _ => "opt-prev-2",
                                            };
                                            pill_button(
                                                id,
                                                format!("{n}"),
                                                active,
                                                accent_bg,
                                                accent_border,
                                                cx.listener(move |this, _, window, cx| {
                                                    this.update_settings(window, |cfg| {
                                                        cfg.overlay_prev_lines = n;
                                                    });
                                                    cx.notify();
                                                }),
                                            )
                                        })),
                                ),
                        )
                        .child(
                            setting_row("Overlay Upcoming Lines", "Lines shown below active lyric")
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .children((1usize..=3).map(|n| {
                                            let active = s.overlay_next_lines == n;
                                            let id: &'static str = match n {
                                                1 => "opt-next-1",
                                                2 => "opt-next-2",
                                                _ => "opt-next-3",
                                            };
                                            pill_button(
                                                id,
                                                format!("{n}"),
                                                active,
                                                accent_bg,
                                                accent_border,
                                                cx.listener(move |this, _, window, cx| {
                                                    this.update_settings(window, |cfg| {
                                                        cfg.overlay_next_lines = n;
                                                    });
                                                    cx.notify();
                                                }),
                                            )
                                        })),
                                ),
                        )
                        .child(self.render_toggle_row(
                            "toggle-autohide-ctrl",
                            "Auto-hide Overlay Controls",
                            "Hide bottom bar in Overlay mode until hovered",
                            s.auto_hide_overlay_controls,
                            accent_bg,
                            accent_border,
                            cx.listener(|this, _, window, cx| {
                                this.update_settings(window, |cfg| {
                                    cfg.auto_hide_overlay_controls =
                                        !cfg.auto_hide_overlay_controls;
                                });
                                cx.notify();
                            }),
                        ))
                        .child(self.render_toggle_row(
                            "toggle-hide-badges",
                            "Hide Overlay Badges",
                            "Minimal floating look without source/offset pills",
                            s.hide_overlay_badges,
                            accent_bg,
                            accent_border,
                            cx.listener(|this, _, window, cx| {
                                this.update_settings(window, |cfg| {
                                    cfg.hide_overlay_badges = !cfg.hide_overlay_badges;
                                });
                                cx.notify();
                            }),
                        )),
                ),
            )
    }

    fn render_accent_picker(
        &self,
        accent_bg: Rgba,
        accent_border: Rgba,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let s = &self.settings;
        let is_custom = s.accent_preset == AccentPreset::Custom;
        let is_focused = self.focused_field == Some(SettingsField::CustomAccentHex);
        let custom_preview = parse_hex_rgb(&self.custom_accent_input)
            .or_else(|| parse_hex_rgb(&s.custom_accent_hex))
            .map(|(r, g, b)| Rgba {
                r: r as f32 / 255.0,
                g: g as f32 / 255.0,
                b: b as f32 / 255.0,
                a: 1.0,
            })
            .unwrap_or(rgb(0x7c5cff).into());

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xf8fafc))
                                    .child("Accent Color"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgba(0xffffff66))
                                    .child("Album-reactive dynamic color or fixed swatch"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(pill_button(
                                "accent-dynamic",
                                "Dynamic",
                                s.accent_preset == AccentPreset::Dynamic,
                                accent_bg,
                                accent_border,
                                cx.listener(|this, _, window, cx| {
                                    this.update_settings(window, |cfg| {
                                        cfg.accent_preset = AccentPreset::Dynamic;
                                    });
                                    cx.notify();
                                }),
                            ))
                            .children(AccentPreset::FIXED_SWATCHES.iter().enumerate().map(
                                |(idx, (preset, name, (r, g, b)))| {
                                    let active = s.accent_preset == *preset;
                                    let swatch_col = Rgba {
                                        r: *r as f32 / 255.0,
                                        g: *g as f32 / 255.0,
                                        b: *b as f32 / 255.0,
                                        a: 1.0,
                                    };
                                    let id = SharedString::from(format!("accent-swatch-{idx}"));
                                    let preset_val = *preset;
                                    div()
                                        .id(id)
                                        .size(px(22.0))
                                        .rounded_full()
                                        .bg(swatch_col)
                                        .border_2()
                                        .border_color(if active {
                                            rgb(0xffffff)
                                        } else {
                                            rgba(0xffffff22)
                                        })
                                        .cursor_pointer()
                                        .hover(|st| st.opacity(0.9))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let _ = name;
                                            this.update_settings(window, |cfg| {
                                                cfg.accent_preset = preset_val;
                                            });
                                            cx.notify();
                                        }))
                                },
                            ))
                            .child(pill_button(
                                "accent-custom",
                                "Custom",
                                is_custom,
                                accent_bg,
                                accent_border,
                                cx.listener(|this, _, window, cx| {
                                    this.update_settings(window, |cfg| {
                                        cfg.accent_preset = AccentPreset::Custom;
                                    });
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            .when(is_custom, |d| {
                let valid = parse_hex_rgb(&self.custom_accent_input).is_some();
                let display = if self.custom_accent_input.is_empty() {
                    if is_focused {
                        "|".to_string()
                    } else {
                        "#7C5CFF".to_string()
                    }
                } else if is_focused {
                    format!("{}|", self.custom_accent_input)
                } else {
                    self.custom_accent_input.clone()
                };
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .size(px(20.0))
                                .rounded_full()
                                .bg(custom_preview)
                                .border_1()
                                .border_color(rgba(0xffffff44)),
                        )
                        .child(
                            div()
                                .id("field-custom-hex")
                                .flex_1()
                                .px_2p5()
                                .py(px(6.0))
                                .rounded_md()
                                .bg(if is_focused {
                                    rgba(0x0f172aff)
                                } else {
                                    rgba(0x05080fcc)
                                })
                                .border_1()
                                .border_color(if is_focused {
                                    accent_border
                                } else if !valid && !self.custom_accent_input.is_empty() {
                                    rgb(0xf87171).into()
                                } else {
                                    rgba(0xffffff1a)
                                })
                                .cursor_text()
                                .text_xs()
                                .text_color(if self.custom_accent_input.is_empty() && !is_focused {
                                    rgba(0xffffff44)
                                } else {
                                    rgb(0xf8fafc)
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        this.focused_field = Some(SettingsField::CustomAccentHex);
                                        window.focus(&this.focus_handle);
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                )
                                .child(display),
                        )
                        .child(mini_action_btn(
                            "paste-custom-hex",
                            "Paste",
                            cx.listener(|this, _, window, cx| {
                                this.focused_field = Some(SettingsField::CustomAccentHex);
                                this.paste_into_field(SettingsField::CustomAccentHex, window, cx);
                                cx.notify();
                            }),
                        )),
                )
            })
    }

    fn populate_general_tab(
        &self,
        body: gpui::Stateful<gpui::Div>,
        accent_bg: Rgba,
        accent_border: Rgba,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let custom_dir_label = self
            .custom_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "lyrics_custom".to_string());

        body
            .child(
                section_card("Playback & Recognition").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            setting_row(
                                "Default Capture Source",
                                "Audio input selected on app launch",
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(pill_button(
                                        "opt-src-loopback",
                                        "System Audio",
                                        self.settings.default_source == CaptureSource::Loopback,
                                        accent_bg,
                                        accent_border,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_settings(window, |s| {
                                                s.default_source = CaptureSource::Loopback;
                                            });
                                            cx.notify();
                                        }),
                                    ))
                                    .child(pill_button(
                                        "opt-src-mic",
                                        "Microphone",
                                        self.settings.default_source == CaptureSource::Mic,
                                        accent_bg,
                                        accent_border,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_settings(window, |s| {
                                                s.default_source = CaptureSource::Mic;
                                            });
                                            cx.notify();
                                        }),
                                    )),
                            ),
                        )
                        .child(self.render_toggle_row(
                            "toggle-autosync-launch",
                            "Auto-Sync on Launch",
                            "Automatically stay synced & detect next song",
                            self.settings.auto_sync_on_launch,
                            accent_bg,
                            accent_border,
                            cx.listener(|this, _, window, cx| {
                                this.update_settings(window, |s| {
                                    s.auto_sync_on_launch = !s.auto_sync_on_launch;
                                });
                                cx.notify();
                            }),
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xf8fafc))
                                        .child("Preferred Lyrics Provider"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1()
                                        .children(
                                            [
                                                ("pref-auto", None),
                                                ("pref-spicy", Some(LyricsSource::SpicyLyrics)),
                                                ("pref-amll", Some(LyricsSource::Amll)),
                                                ("pref-netease", Some(LyricsSource::NetEase)),
                                                ("pref-lrclib", Some(LyricsSource::LrcLib)),
                                                ("pref-custom", Some(LyricsSource::Custom)),
                                            ]
                                            .into_iter()
                                            .map(|(id, provider)| {
                                                let active = self.settings.preferred_lyrics_provider
                                                    == provider;
                                                let label = match provider {
                                                    None => "Auto (Best)",
                                                    Some(src) => source_label(src),
                                                };
                                                pill_button(
                                                    id,
                                                    label,
                                                    active,
                                                    accent_bg,
                                                    accent_border,
                                                    cx.listener(move |this, _, window, cx| {
                                                        this.set_preferred_provider(
                                                            provider, window,
                                                        );
                                                        cx.notify();
                                                    }),
                                                )
                                            }),
                                        ),
                                ),
                        ),
                ),
            )
            .child(
                section_card("Storage & Updates").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            setting_row("Custom Lyrics Folder", custom_dir_label).child(
                                pill_button(
                                    "btn-open-custom-dir",
                                    "Open Folder",
                                    false,
                                    accent_bg,
                                    accent_border,
                                    cx.listener(|this, _, _, _| {
                                        let path = this
                                            .custom_dir
                                            .clone()
                                            .unwrap_or_else(|| "lyrics_custom".into());
                                        open_folder_in_file_manager(&path);
                                    }),
                                ),
                            ),
                        )
                        .child(
                            setting_row(
                                "Lyrics Cache",
                                format!(
                                    "{} cached {} stored locally",
                                    self.cache_file_count,
                                    if self.cache_file_count == 1 {
                                        "file"
                                    } else {
                                        "files"
                                    }
                                ),
                            )
                            .child(pill_button(
                                "btn-clear-cache",
                                "Clear Cache",
                                false,
                                accent_bg,
                                accent_border,
                                cx.listener(|this, _, _, cx| {
                                    this.clear_lyrics_cache();
                                    cx.notify();
                                }),
                            )),
                        )
                        .child(
                            setting_row(
                                format!("LuckyMatch v{}", env!("CARGO_PKG_VERSION")),
                                self.update_status_description(),
                            )
                            .child(match &self.update_state {
                                UpdateState::Available(info) => {
                                    let rel = info.clone();
                                    pill_button(
                                        "settings-install-update",
                                        format!("Install v{}", info.version),
                                        true,
                                        accent_bg,
                                        accent_border,
                                        cx.listener(move |this, _, _, cx| {
                                            this.install_update(rel.clone());
                                            cx.notify();
                                        }),
                                    )
                                    .into_any_element()
                                }
                                UpdateState::Checking => div()
                                    .px_2p5()
                                    .py(px(4.0))
                                    .rounded_md()
                                    .bg(rgba(0xffffff0e))
                                    .border_1()
                                    .border_color(rgba(0xffffff18))
                                    .text_xs()
                                    .text_color(rgba(0xffffff77))
                                    .child("Checking…")
                                    .into_any_element(),
                                UpdateState::Downloading { .. }
                                | UpdateState::Launching { .. } => div()
                                    .px_2p5()
                                    .py(px(4.0))
                                    .rounded_md()
                                    .bg(rgba(0xffffff0e))
                                    .border_1()
                                    .border_color(rgba(0xffffff18))
                                    .text_xs()
                                    .text_color(rgba(0xffffff77))
                                    .child("Working…")
                                    .into_any_element(),
                                _ => pill_button(
                                    "settings-check-updates",
                                    "Check for Updates",
                                    false,
                                    accent_bg,
                                    accent_border,
                                    cx.listener(|this, _, _, cx| {
                                        this.check_for_updates();
                                        cx.notify();
                                    }),
                                )
                                .into_any_element(),
                            }),
                        ),
                ),
            )
    }

    fn populate_keys_tab(
        &self,
        body: gpui::Stateful<gpui::Div>,
        accent_border: Rgba,
        accent_solid: Rgba,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let config_path_label = writable_config_path().display().to_string();

        body.child(
            section_card("Lyrics & Metadata Keys").child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.render_key_input(
                        "field-spotify-id",
                        "Spotify Client ID",
                        "Enter Spotify Client ID...",
                        SettingsField::SpotifyClientId,
                        &self.spotify_client_id_input,
                        false,
                        true,
                        accent_border,
                        cx,
                    ))
                    .child(self.render_key_input(
                        "field-spotify-secret",
                        "Spotify Client Secret",
                        "Enter Spotify Client Secret...",
                        SettingsField::SpotifyClientSecret,
                        &self.spotify_client_secret_input,
                        true,
                        self.show_spotify_secret,
                        accent_border,
                        cx,
                    ))
                    .child(self.render_key_input(
                        "field-spicy-key",
                        "Spicy Lyrics API Key",
                        "Enter Spicy Lyrics API Key...",
                        SettingsField::SpicyLyricsApiKey,
                        &self.spicy_lyrics_api_key_input,
                        true,
                        self.show_spicy_key,
                        accent_border,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .pt_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("btn-save-keys")
                                            .px_3()
                                            .py(px(6.0))
                                            .rounded_md()
                                            .bg(accent_solid)
                                            .hover(|s| s.opacity(0.9))
                                            .cursor_pointer()
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(0x070a10))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_credentials();
                                                cx.notify();
                                            }))
                                            .child("Save Keys"),
                                    )
                                    .when_some(
                                        self.credentials_status.clone(),
                                        |d, (msg, is_err)| {
                                            d.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(if is_err {
                                                        rgb(0xfca5a5)
                                                    } else {
                                                        rgb(0x4ade80)
                                                    })
                                                    .child(msg),
                                            )
                                        },
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgba(0xffffff44))
                                    .truncate()
                                    .child(config_path_label),
                            ),
                    ),
            ),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_key_input(
        &self,
        id: &'static str,
        label: &'static str,
        placeholder: &'static str,
        field: SettingsField,
        value: &str,
        is_secret: bool,
        revealed: bool,
        accent_border: Rgba,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_focused = self.focused_field == Some(field);
        let accent_bg = self.accent_color(0.20);

        let display_text: SharedString = if value.is_empty() {
            if is_focused {
                "|".into()
            } else {
                placeholder.into()
            }
        } else {
            let shown = if is_secret && !revealed {
                mask_secret(value)
            } else {
                value.to_string()
            };
            if is_focused {
                format!("{shown}|").into()
            } else {
                shown.into()
            }
        };

        let paste_id: &'static str = match field {
            SettingsField::SpotifyClientId => "paste-spotify-id",
            SettingsField::SpotifyClientSecret => "paste-spotify-secret",
            SettingsField::SpicyLyricsApiKey => "paste-spicy-key",
            SettingsField::CustomAccentHex => "paste-custom-hex",
        };
        let clear_id: &'static str = match field {
            SettingsField::SpotifyClientId => "clear-spotify-id",
            SettingsField::SpotifyClientSecret => "clear-spotify-secret",
            SettingsField::SpicyLyricsApiKey => "clear-spicy-key",
            SettingsField::CustomAccentHex => "clear-custom-hex",
        };
        let reveal_id: &'static str = match field {
            SettingsField::SpotifyClientId => "reveal-spotify-id",
            SettingsField::SpotifyClientSecret => "reveal-spotify-secret",
            SettingsField::SpicyLyricsApiKey => "reveal-spicy-key",
            SettingsField::CustomAccentHex => "reveal-custom-hex",
        };

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0xe2e8f0))
                            .child(label),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when(is_secret, |d| {
                                d.child(mini_action_btn(
                                    reveal_id,
                                    if revealed { "Hide" } else { "Show" },
                                    cx.listener(move |this, _, _, cx| {
                                        this.toggle_secret_visibility(field);
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(mini_action_btn(
                                paste_id,
                                "Paste",
                                cx.listener(move |this, _, window, cx| {
                                    this.focused_field = Some(field);
                                    this.paste_into_field(field, window, cx);
                                    cx.notify();
                                }),
                            ))
                            .when(!value.is_empty(), |d| {
                                d.child(mini_action_btn(
                                    clear_id,
                                    "Clear",
                                    cx.listener(move |this, _, _, cx| {
                                        this.clear_field(field);
                                        cx.notify();
                                    }),
                                ))
                            }),
                    ),
            )
            .child(
                div()
                    .id(id)
                    .w_full()
                    .px_2p5()
                    .py(px(7.0))
                    .rounded_md()
                    .bg(if is_focused {
                        rgba(0x0f172aff)
                    } else {
                        rgba(0x05080fcc)
                    })
                    .border_1()
                    .border_color(if is_focused {
                        accent_border
                    } else {
                        rgba(0xffffff1a)
                    })
                    .when(is_focused, |d| d.shadow_sm())
                    .cursor_text()
                    .overflow_hidden()
                    .text_xs()
                    .text_color(if value.is_empty() && !is_focused {
                        rgba(0xffffff44)
                    } else if is_focused && value.is_empty() {
                        accent_border
                    } else {
                        rgb(0xf8fafc)
                    })
                    .hover(|s| s.border_color(accent_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.focused_field = Some(field);
                            window.focus(&this.focus_handle);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(display_text),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_opacity_control(
        &self,
        prefix: &'static str,
        label: &'static str,
        value: f32,
        min: f32,
        max: f32,
        presets: &'static [f32],
        is_overlay: bool,
        accent_bg: Rgba,
        accent_border: Rgba,
        accent_solid: Rgba,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pct = (value * 100.0).round() as i32;
        let fill_frac = ((value - min) / (max - min)).clamp(0.0, 1.0);
        let minus_id: &'static str = if is_overlay {
            "overlay-opacity-minus"
        } else {
            "full-opacity-minus"
        };
        let plus_id: &'static str = if is_overlay {
            "overlay-opacity-plus"
        } else {
            "full-opacity-plus"
        };

        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0xf8fafc))
                            .child(label),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(pill_button(
                                minus_id,
                                "-5%",
                                false,
                                accent_bg,
                                accent_border,
                                cx.listener(move |this, _, window, cx| {
                                    this.update_settings(window, |s| {
                                        if is_overlay {
                                            s.overlay_opacity =
                                                ((s.overlay_opacity * 20.0).round() / 20.0 - 0.05)
                                                    .clamp(min, max);
                                        } else {
                                            s.full_opacity =
                                                ((s.full_opacity * 20.0).round() / 20.0 - 0.05)
                                                    .clamp(min, max);
                                        }
                                    });
                                    cx.notify();
                                }),
                            ))
                            .child(
                                div()
                                    .w(px(42.0))
                                    .text_center()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xffffff))
                                    .child(format!("{pct}%")),
                            )
                            .child(pill_button(
                                plus_id,
                                "+5%",
                                false,
                                accent_bg,
                                accent_border,
                                cx.listener(move |this, _, window, cx| {
                                    this.update_settings(window, |s| {
                                        if is_overlay {
                                            s.overlay_opacity =
                                                ((s.overlay_opacity * 20.0).round() / 20.0 + 0.05)
                                                    .clamp(min, max);
                                        } else {
                                            s.full_opacity =
                                                ((s.full_opacity * 20.0).round() / 20.0 + 0.05)
                                                    .clamp(min, max);
                                        }
                                    });
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            // Visual progress bar + quick preset buttons
            .child(
                div()
                    .w_full()
                    .h(px(5.0))
                    .rounded_full()
                    .bg(rgba(0xffffff16))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(fill_frac))
                            .rounded_full()
                            .bg(accent_solid),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(presets.iter().enumerate().map(|(idx, &preset)| {
                        let active = (value - preset).abs() < 0.025;
                        let btn_id = format!("{prefix}-preset-{idx}");
                        div()
                            .id(SharedString::from(btn_id))
                            .px_2()
                            .py(px(2.0))
                            .rounded_sm()
                            .border_1()
                            .border_color(if active {
                                accent_border
                            } else {
                                rgba(0xffffff12)
                            })
                            .bg(if active {
                                accent_bg
                            } else {
                                rgba(0xffffff08)
                            })
                            .hover(|s| s.bg(rgba(0xffffff18)))
                            .cursor_pointer()
                            .text_xs()
                            .text_color(if active {
                                rgb(0xffffff)
                            } else {
                                rgba(0xffffff88)
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.update_settings(window, |s| {
                                    if is_overlay {
                                        s.overlay_opacity = preset;
                                    } else {
                                        s.full_opacity = preset;
                                    }
                                });
                                cx.notify();
                            }))
                            .child(format!("{}%", (preset * 100.0).round() as i32))
                    })),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_toggle_row(
        &self,
        id: &'static str,
        title: &'static str,
        subtitle: &'static str,
        enabled: bool,
        accent_bg: Rgba,
        accent_border: Rgba,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> impl IntoElement {
        setting_row(title, subtitle).child(pill_button(
            id,
            if enabled { "ON" } else { "OFF" },
            enabled,
            accent_bg,
            accent_border,
            on_click,
        ))
    }

    fn update_status_description(&self) -> String {
        match &self.update_state {
            UpdateState::Idle => "Click to check GitHub Releases".to_string(),
            UpdateState::Checking => "Checking for updates…".to_string(),
            UpdateState::UpToDate => "You are on the latest version".to_string(),
            UpdateState::Available(info) => format!("Version v{} is available", info.version),
            UpdateState::Downloading { version, progress } => match progress {
                Some(p) => format!("Downloading v{version} ({}%)", (p * 100.0).round() as u32),
                None => format!("Downloading v{version}…"),
            },
            UpdateState::Launching { version } => format!("Launching v{version} installer…"),
            UpdateState::Error(msg) => format!("Error: {msg}"),
        }
    }
}

fn section_card(title: &'static str) -> gpui::Div {
    div()
        .w_full()
        .p_3()
        .rounded_lg()
        .bg(rgba(0xffffff08))
        .border_1()
        .border_color(rgba(0xffffff12))
        .flex()
        .flex_col()
        .gap_2p5()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .text_color(rgba(0xffffff99))
                .child(title.to_uppercase()),
        )
}

fn setting_row(title: impl Into<SharedString>, subtitle: impl Into<SharedString>) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xf8fafc))
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgba(0xffffff66))
                        .truncate()
                        .child(subtitle.into()),
                ),
        )
}

fn mini_action_btn(
    id: &'static str,
    label: &'static str,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_1p5()
        .py(px(2.0))
        .rounded_sm()
        .bg(rgba(0xffffff10))
        .hover(|s| s.bg(rgba(0xffffff22)))
        .cursor_pointer()
        .text_xs()
        .text_color(rgba(0xffffffcc))
        .on_click(on_click)
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_clipboard_and_masks_secrets() {
        assert_eq!(sanitize_clipboard_text("abc\r\n123\t!"), "abc123!");
        assert_eq!(mask_secret(""), "");
        assert_eq!(mask_secret("secret"), "••••••");
        assert_eq!(mask_secret(&"a".repeat(50)).chars().count(), 32);
    }

    #[test]
    fn cycles_settings_fields_forward_and_backward() {
        let f = SettingsField::SpotifyClientId;
        assert_eq!(f.next(), SettingsField::SpotifyClientSecret);
        assert_eq!(f.next().next(), SettingsField::SpicyLyricsApiKey);
        assert_eq!(f.next().next().next(), SettingsField::SpotifyClientId);
        assert_eq!(f.prev(), SettingsField::SpicyLyricsApiKey);
        assert_eq!(
            SettingsField::CustomAccentHex.next(),
            SettingsField::CustomAccentHex
        );
    }
}
