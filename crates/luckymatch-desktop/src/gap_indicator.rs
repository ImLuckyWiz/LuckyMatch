use std::f32::consts::{FRAC_PI_2, TAU};

use gpui::{
    canvas, div, point, prelude::*, px, relative, rgb, rgba, FontWeight, PathBuilder, Rgba,
};
use luckymatch_core::{GAP_CUE_SEC, GAP_WARNING_SEC};

use crate::settings::{
    DesktopSettings, GapAlignment, GapDirection, GapIndicatorStyle, LyricsAlignment,
};

pub const PREVIEW_CYCLE_SEC: f64 = 7.0;
pub const PREVIEW_GAP_DUR_SEC: f64 = 4.5;

pub struct GapRenderParams {
    pub progress: f64,
    pub remaining_sec: f64,
    pub pos_sec: f64,
    pub open_factor: f32,
    pub style: GapIndicatorStyle,
    pub direction: GapDirection,
    pub show_countdown: bool,
    pub show_cue: bool,
    pub warning_pulse: bool,
    pub size_scale: f32,
    pub alignment: GapAlignment,
    pub accent: Rgba,
    pub reduce_motion: bool,
}

pub fn render_gap_indicator(params: GapRenderParams) -> impl IntoElement {
    let sz = params.size_scale;
    let open = params.open_factor.clamp(0.0, 1.0);
    let p = params.progress.clamp(0.0, 1.0);
    let q = match params.direction {
        GapDirection::Fill => p,
        GapDirection::Empty => 1.0 - p,
    }
    .clamp(0.0, 1.0) as f32;

    let urgent = params.warning_pulse && params.remaining_sec <= GAP_WARNING_SEC;
    let active_color = if urgent {
        Rgba {
            r: 1.0,
            g: 0.604,
            b: 0.239,
            a: 1.0,
        }
    } else {
        Rgba {
            a: 1.0,
            ..params.accent
        }
    };

    let breathe = if urgent && !params.reduce_motion {
        let wave = 0.5 - 0.5 * (params.pos_sec * std::f64::consts::PI * 4.0).cos() as f32;
        1.0 + 0.16 * wave
    } else {
        1.0
    };

    let target_height = (30.0 + 20.0 * sz) * open;
    let centered = params.alignment == GapAlignment::Center;

    let mut row = div()
        .w_full()
        .h(px(target_height))
        .overflow_hidden()
        .opacity(open)
        .flex()
        .items_center()
        .gap(px(12.0 * sz))
        .when(centered, |d| d.justify_center());

    match params.style {
        GapIndicatorStyle::Dots => {
            let dot_size = 14.0 * sz * breathe;
            let mut dots_row = div()
                .flex()
                .items_center()
                .gap(px(9.0 * sz))
                .flex_none();
            for i in 0..3 {
                let f = (q * 3.0 - i as f32).clamp(0.0, 1.0);
                let fill_size = (dot_size * f).max(0.0);
                let fill_alpha = 0.30 + f * 0.70;
                dots_row = dots_row.child(
                    div()
                        .size(px(dot_size))
                        .rounded_full()
                        .bg(rgba(0xffffff28))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(f > 0.01, |d| {
                            d.child(
                                div()
                                    .size(px(fill_size))
                                    .rounded_full()
                                    .bg(Rgba {
                                        a: fill_alpha,
                                        ..active_color
                                    }),
                            )
                        }),
                );
            }
            row = row.child(dots_row);
        }
        GapIndicatorStyle::Wave => {
            let dot_size = 14.0 * sz;
            let mut wave_row = div()
                .flex()
                .items_center()
                .gap(px(9.0 * sz))
                .flex_none();
            for i in 0..5 {
                let f = (q * 5.0 - i as f32).clamp(0.0, 1.0);
                let alpha = 0.25 + f * 0.75;
                let bounce = if params.reduce_motion {
                    0.0
                } else {
                    (params.pos_sec * 4.0 - i as f64 * 0.8).sin().abs() as f32 * 9.0 * sz
                };
                wave_row = wave_row.child(
                    div()
                        .size(px(dot_size))
                        .mb(px(bounce))
                        .rounded_full()
                        .bg(Rgba {
                            a: alpha,
                            ..active_color
                        }),
                );
            }
            row = row.child(wave_row);
        }
        GapIndicatorStyle::Ring => {
            let ring_px = 44.0 * sz * breathe;
            let stroke_px = 4.5 * sz;
            let countdown_text = if params.show_countdown {
                Some(format!("{}", params.remaining_sec.ceil().max(1.0) as u32))
            } else {
                None
            };
            let track_color = Rgba {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.16,
            };
            let ring_canvas = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let center = bounds.center();
                    let radius = (bounds.size.width.min(bounds.size.height) - px(stroke_px)) * 0.5;
                    if radius <= px(1.0) {
                        return;
                    }
                    let segments = 48usize;
                    let mut track = PathBuilder::stroke(px(stroke_px));
                    for step in 0..=segments {
                        let angle = -FRAC_PI_2 + TAU * (step as f32 / segments as f32);
                        let pt = point(
                            center.x + radius * angle.cos(),
                            center.y + radius * angle.sin(),
                        );
                        if step == 0 {
                            track.move_to(pt);
                        } else {
                            track.line_to(pt);
                        }
                    }
                    if let Ok(path) = track.build() {
                        window.paint_path(path, track_color);
                    }

                    if q > 0.005 {
                        let arc_steps = ((segments as f32 * q).ceil() as usize).max(2);
                        let mut arc = PathBuilder::stroke(px(stroke_px));
                        for step in 0..=arc_steps {
                            let frac = (step as f32 / arc_steps as f32) * q;
                            let angle = -FRAC_PI_2 + TAU * frac;
                            let pt = point(
                                center.x + radius * angle.cos(),
                                center.y + radius * angle.sin(),
                            );
                            if step == 0 {
                                arc.move_to(pt);
                            } else {
                                arc.line_to(pt);
                            }
                        }
                        if let Ok(path) = arc.build() {
                            window.paint_path(path, active_color);
                        }
                    }
                },
            )
            .size_full();

            row = row.child(
                div()
                    .relative()
                    .size(px(ring_px))
                    .flex_none()
                    .child(ring_canvas)
                    .when_some(countdown_text, |d, txt| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(13.0 * sz))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xffffff))
                                .child(txt),
                        )
                    }),
            );
        }
        GapIndicatorStyle::Bar => {
            let track_h = 8.0 * sz;
            row = row.child(
                div()
                    .flex_1()
                    .max_w(px(360.0))
                    .h(px(track_h))
                    .rounded_full()
                    .bg(rgba(0xffffff22))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(q))
                            .rounded_full()
                            .bg(active_color),
                    ),
            );
        }
    }

    if params.show_countdown && params.style != GapIndicatorStyle::Ring {
        row = row.child(
            div()
                .flex_none()
                .text_size(px(13.0 * sz))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgba(0xffffff88))
                .child(format!("{:.1}s", params.remaining_sec.max(0.0))),
        );
    }

    if params.show_cue && params.remaining_sec <= GAP_CUE_SEC {
        let cue_num = (params.remaining_sec.ceil() as i32).clamp(1, 3);
        row = row.child(
            div()
                .flex_none()
                .text_size(px(24.0 * sz))
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_color(active_color)
                .child(format!("{cue_num}")),
        );
    }

    row
}

pub fn render_customization_preview(
    settings: &DesktopSettings,
    preview_time_sec: f64,
    accent: Rgba,
) -> impl IntoElement {
    let t = preview_time_sec.rem_euclid(PREVIEW_CYCLE_SEC);
    let in_gap = t < PREVIEW_GAP_DUR_SEC;
    let center_lyrics = settings.lyrics_alignment == LyricsAlignment::Center;
    let font_px = 18.0 * settings.font_scale.min(1.15);

    let line2_progress = if in_gap {
        0.0
    } else {
        ((t - PREVIEW_GAP_DUR_SEC) / (PREVIEW_CYCLE_SEC - PREVIEW_GAP_DUR_SEC)).clamp(0.0, 1.0)
            as f32
    };

    let mut stage = div()
        .w_full()
        .px_4()
        .py_3()
        .rounded_lg()
        .bg(rgba(0x05080fcc))
        .border_1()
        .border_color(rgba(0xffffff14))
        .flex()
        .flex_col()
        .gap_2();

    // Past line
    stage = stage.child(
        div()
            .w_full()
            .when(center_lyrics, |d| d.text_center())
            .text_size(px((14.0 * settings.font_scale).min(17.0)))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgba(0xffffff55))
            .child("Hold on to the silence"),
    );

    // Live gap slot
    if in_gap && settings.gap_indicator_enabled {
        let progress = (t / PREVIEW_GAP_DUR_SEC).clamp(0.0, 1.0);
        let remaining = (PREVIEW_GAP_DUR_SEC - t).max(0.0);
        stage = stage.child(render_gap_indicator(GapRenderParams {
            progress,
            remaining_sec: remaining,
            pos_sec: t,
            open_factor: 1.0,
            style: settings.gap_style,
            direction: settings.gap_direction,
            show_countdown: settings.gap_show_countdown,
            show_cue: settings.gap_show_cue,
            warning_pulse: settings.gap_warning_pulse,
            size_scale: settings.gap_size.scale(),
            alignment: settings.gap_alignment,
            accent,
            reduce_motion: settings.reduce_motion,
        }));
    }

    // Active / upcoming line
    let next_text = "Now let the music take control";
    if in_gap {
        stage = stage.child(
            div()
                .w_full()
                .when(center_lyrics, |d| d.text_center())
                .text_size(px(font_px))
                .font_weight(FontWeight::BOLD)
                .text_color(rgba(0xffffffaa))
                .child(next_text),
        );
    } else {
        stage = stage.child(
            div()
                .w_full()
                .flex()
                .when(center_lyrics, |d| d.justify_center())
                .child(
                    div()
                        .relative()
                        .text_size(px(font_px))
                        .font_weight(FontWeight::BOLD)
                        .child(
                            div()
                                .whitespace_nowrap()
                                .text_color(rgba(0xffffff4d))
                                .child(next_text),
                        )
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .h_full()
                                .w(relative(line2_progress))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_color(rgb(0xffffff))
                                        .child(next_text),
                                ),
                        ),
                ),
        );
    }

    stage
}
