pub mod clock;

pub use clock::{
    compute_song_end_trigger_sec, evaluate_lyrics, evaluate_lyrics_with_config, ActiveGap,
    GapConfig, GapKind, PlaybackClock, SyllableProgress, SyncSnapshot, DEFAULT_HOLD_GAP_SEC,
    DEFAULT_MIN_GAP_SEC, GAP_CUE_SEC, GAP_LEAD_IN_SEC, GAP_WARNING_SEC,
    SONG_END_DURATION_BUFFER_SEC, SONG_END_LYRICS_BUFFER_SEC,
};
