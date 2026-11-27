use gpui::{
    div, prelude::*, px, relative, rgb, rgba, Context, FontWeight, MouseButton, Rgba, SharedString,
};
use luckymatch_core::LyricsSource;

use crate::app_view::{pill_button, source_label, LuckyMatchView};
use crate::audio_capture::CaptureSource;
use crate::backend::UpdateState;
use crate::settings::{
    open_folder_in_file_manager, writable_config_path, FONT_SCALE_LARGE, FONT_SCALE_NORMAL,
    FONT_SCALE_SMALL, FULL_OPACITY_MAX, FULL_OPACITY_MIN, HOLD_GAP_MAX_SEC, HOLD_GAP_MIN_SEC,
    OVERLAY_OPACITY_MAX, OVERLAY_OPACITY_MIN,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsField {
    SpotifyClientId,
    SpotifyClientSecret,
    SpicyLyricsApiKey,
}

impl SettingsField {
    pub fn next(self) -> Self {
        match self {
            SettingsField::SpotifyClientId => SettingsField::SpotifyClientSecret,
            SettingsField::SpotifyClientSecret => SettingsField::SpicyLyricsApiKey,
            SettingsField::SpicyLyricsApiKey => SettingsField::SpotifyClientId,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            SettingsField::SpotifyClientId => SettingsField::SpicyLyricsApiKey,
            SettingsField::SpotifyClientSecret => SettingsField::SpotifyClientId,
            SettingsField::SpicyLyricsApiKey => SettingsField::SpotifyClientSecret,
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
        let accent_solid = self.accent_color(0.90);

        let config_path_label = writable_config_path().display().to_string();
        let custom_dir_label = self
            .custom_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "lyrics_custom".to_string());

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
            // Scrollable content body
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
                    // Section 1: Credentials
                    .child(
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
                    // Section 2: Overlay & Appearance
                    .child(
                        section_card("Overlay & Appearance").child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                // Overlay Opacity
                                .child(self.render_opacity_control(
                                    "overlay-opacity",
                                    "Overlay Opacity",
                                    self.settings.overlay_opacity,
                                    OVERLAY_OPACITY_MIN,
                                    OVERLAY_OPACITY_MAX,
                                    &[0.50, 0.70, 0.85, 1.0],
                                    true,
                                    accent_bg,
                                    accent_border,
                                    accent_solid,
                                    cx,
                                ))
                                // Full Opacity
                                .child(self.render_opacity_control(
                                    "full-opacity",
                                    "Full Window Opacity",
                                    self.settings.full_opacity,
                                    FULL_OPACITY_MIN,
                                    FULL_OPACITY_MAX,
                                    &[0.70, 0.85, 0.95, 1.0],
                                    false,
                                    accent_bg,
                                    accent_border,
                                    accent_solid,
                                    cx,
                                ))
                                // Overlay Previous Lines
                                .child(
                                    setting_row("Overlay Previous Lines", "Lines shown above active lyric")
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .children((0usize..=2).map(|n| {
                                                    let active = self.settings.overlay_prev_lines == n;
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
                                                            this.update_settings(window, |s| {
                                                                s.overlay_prev_lines = n;
                                                            });
                                                            cx.notify();
                                                        }),
                                                    )
                                                })),
                                        ),
                                )
                                // Overlay Next Lines
                                .child(
                                    setting_row("Overlay Upcoming Lines", "Lines shown below active lyric")
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .children((1usize..=3).map(|n| {
                                                    let active = self.settings.overlay_next_lines == n;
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
                                                            this.update_settings(window, |s| {
                                                                s.overlay_next_lines = n;
                                                            });
                                                            cx.notify();
                                                        }),
                                                    )
                                                })),
                                        ),
                                )
                                // Lyrics Font Size
                                .child(
                                    setting_row(
                                        "Lyrics Font Size",
                                        format!("Current scale: {:.2}×", self.settings.font_scale),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(pill_button(
                                                "opt-font-small",
                                                "Small",
                                                (self.settings.font_scale - FONT_SCALE_SMALL).abs()
                                                    < 0.04,
                                                accent_bg,
                                                accent_border,
                                                cx.listener(|this, _, window, cx| {
                                                    this.update_settings(window, |s| {
                                                        s.font_scale = FONT_SCALE_SMALL;
                                                    });
                                                    cx.notify();
                                                }),
                                            ))
                                            .child(pill_button(
                                                "opt-font-normal",
                                                "Normal",
                                                (self.settings.font_scale - FONT_SCALE_NORMAL).abs()
                                                    < 0.04,
                                                accent_bg,
                                                accent_border,
                                                cx.listener(|this, _, window, cx| {
                                                    this.update_settings(window, |s| {
                                                        s.font_scale = FONT_SCALE_NORMAL;
                                                    });
                                                    cx.notify();
                                                }),
                                            ))
                                            .child(pill_button(
                                                "opt-font-large",
                                                "Large",
                                                (self.settings.font_scale - FONT_SCALE_LARGE).abs()
                                                    < 0.04,
                                                accent_bg,
                                                accent_border,
                                                cx.listener(|this, _, window, cx| {
                                                    this.update_settings(window, |s| {
                                                        s.font_scale = FONT_SCALE_LARGE;
                                                    });
                                                    cx.notify();
                                                }),
                                            )),
                                    ),
                                )
                                // Toggles
                                .child(self.render_toggle_row(
                                    "toggle-bg-vocals",
                                    "Show Background Vocals",
                                    "Display secondary harmonies under lead lines",
                                    self.settings.show_background_vocals,
                                    accent_bg,
                                    accent_border,
                                    cx.listener(|this, _, window, cx| {
                                        this.update_settings(window, |s| {
                                            s.show_background_vocals = !s.show_background_vocals;
                                        });
                                        cx.notify();
                                    }),
                                ))
                                .child(self.render_toggle_row(
                                    "toggle-inst-dots",
                                    "Show Instrumental Dots",
                                    "Animated dots during instrumental breaks",
                                    self.settings.show_instrumental_dots,
                                    accent_bg,
                                    accent_border,
                                    cx.listener(|this, _, window, cx| {
                                        this.update_settings(window, |s| {
                                            s.show_instrumental_dots = !s.show_instrumental_dots;
                                        });
                                        cx.notify();
                                    }),
                                ))
                                .child(self.render_toggle_row(
                                    "toggle-autohide-ctrl",
                                    "Auto-hide Overlay Controls",
                                    "Hide bottom bar in Overlay mode until hovered",
                                    self.settings.auto_hide_overlay_controls,
                                    accent_bg,
                                    accent_border,
                                    cx.listener(|this, _, window, cx| {
                                        this.update_settings(window, |s| {
                                            s.auto_hide_overlay_controls =
                                                !s.auto_hide_overlay_controls;
                                        });
                                        cx.notify();
                                    }),
                                ))
                                .child(self.render_toggle_row(
                                    "toggle-hide-badges",
                                    "Hide Overlay Badges",
                                    "Minimal floating look without source/offset pills",
                                    self.settings.hide_overlay_badges,
                                    accent_bg,
                                    accent_border,
                                    cx.listener(|this, _, window, cx| {
                                        this.update_settings(window, |s| {
                                            s.hide_overlay_badges = !s.hide_overlay_badges;
                                        });
                                        cx.notify();
                                    }),
                                ))
                                .child(self.render_toggle_row(
                                    "toggle-dynamic-accent",
                                    "Dynamic Album Accent Color",
                                    "Tint background & highlights from cover art",
                                    self.settings.dynamic_accent,
                                    accent_bg,
                                    accent_border,
                                    cx.listener(|this, _, window, cx| {
                                        this.update_settings(window, |s| {
                                            s.dynamic_accent = !s.dynamic_accent;
                                        });
                                        cx.notify();
                                    }),
                                )),
                        ),
                    )
                    // Section 3: Playback & Recognition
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
                                                self.settings.default_source
                                                    == CaptureSource::Loopback,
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
                                                        let active = self
                                                            .settings
                                                            .preferred_lyrics_provider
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
                                                            cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.set_preferred_provider(
                                                                        provider, window,
                                                                    );
                                                                    cx.notify();
                                                                },
                                                            ),
                                                        )
                                                    }),
                                                ),
                                        ),
                                )
                                .child(
                                    setting_row(
                                        "Instrumental Gap Threshold",
                                        "Seconds between lines before showing dots",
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
                                                    this.update_settings(window, |s| {
                                                        s.hold_gap_sec = (s.hold_gap_sec - 0.5)
                                                            .clamp(
                                                                HOLD_GAP_MIN_SEC,
                                                                HOLD_GAP_MAX_SEC,
                                                            );
                                                    });
                                                    cx.notify();
                                                }),
                                            ))
                                            .child(
                                                div()
                                                    .w(px(46.0))
                                                    .text_center()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(0xffffff))
                                                    .child(format!(
                                                        "{:.1}s",
                                                        self.settings.hold_gap_sec
                                                    )),
                                            )
                                            .child(pill_button(
                                                "opt-gap-plus",
                                                "+0.5s",
                                                false,
                                                accent_bg,
                                                accent_border,
                                                cx.listener(|this, _, window, cx| {
                                                    this.update_settings(window, |s| {
                                                        s.hold_gap_sec = (s.hold_gap_sec + 0.5)
                                                            .clamp(
                                                                HOLD_GAP_MIN_SEC,
                                                                HOLD_GAP_MAX_SEC,
                                                            );
                                                    });
                                                    cx.notify();
                                                }),
                                            )),
                                    ),
                                ),
                        ),
                    )
                    // Section 4: Storage & Updates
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
        };
        let clear_id: &'static str = match field {
            SettingsField::SpotifyClientId => "clear-spotify-id",
            SettingsField::SpotifyClientSecret => "clear-spotify-secret",
            SettingsField::SpicyLyricsApiKey => "clear-spicy-key",
        };
        let reveal_id: &'static str = match field {
            SettingsField::SpotifyClientId => "reveal-spotify-id",
            SettingsField::SpotifyClientSecret => "reveal-spotify-secret",
            SettingsField::SpicyLyricsApiKey => "reveal-spicy-key",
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
                                cx.listener(move |this, _, _, cx| {
                                    this.focused_field = Some(field);
                                    this.paste_into_field(field, cx);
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
    }
}
