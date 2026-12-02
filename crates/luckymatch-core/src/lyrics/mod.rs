pub mod cache;
pub mod lrc;
pub mod model;
pub mod normalize;
pub mod romanize;
pub mod ttml;
pub mod waterfall;
pub mod yrc;

pub use model::{
    LyricsDocument, LyricsKind, LyricsLine, LyricsResult, LyricsSource, Syllable, VocalTrack,
};
pub use romanize::{populate_romanization, romanize_line};
pub use waterfall::{
    fetch_lyrics, fetch_lyrics_for_provider, fetch_lyrics_fresh, fetch_lyrics_streaming,
    fetch_lyrics_streaming_all, fetch_lyrics_streaming_all_fresh, fetch_lyrics_streaming_fresh,
    refresh_lyrics_for_provider, LyricsQuery,
};
