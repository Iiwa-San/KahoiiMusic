use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct PlaylistItem {
    #[serde(default, alias = "id")]
    pub id: String,
    #[serde(default, alias = "title")]
    pub title: String,
    #[serde(default, alias = "author", alias = "artist")]
    pub author: String,
    #[serde(default, alias = "durationSeconds", alias = "duration")]
    pub duration_seconds: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct UserPlaylist {
    #[serde(default, alias = "id")]
    pub id: String,
    #[serde(default, alias = "name")]
    pub name: String,
    #[serde(default, alias = "createdAt")]
    pub created_at: i64,
    #[serde(default, alias = "items")]
    pub items: Vec<PlaylistItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(i32)]
pub enum LoopMode {
    Off = 0,
    All = 1,
    One = 2,
    Shuffle = 3,
}

impl Default for LoopMode {
    fn default() -> Self {
        LoopMode::Off
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct SearchResultBatch {
    pub items: Vec<PlaylistItem>,
    pub next_continuation_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct ArtistItem {
    pub id: String,
    pub name: String,
    pub subscribers: String,
    pub thumbnail_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct PlaylistSearchItem {
    pub id: String,
    pub title: String,
    pub author: String,
    pub track_count_text: String,
    pub thumbnail_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct StructuredSearchResult {
    pub tracks: Vec<PlaylistItem>,
    pub next_continuation_token: Option<String>,
    pub artists: Vec<ArtistItem>,
    pub playlists: Vec<PlaylistSearchItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct ArtistProfileResult {
    pub artist: ArtistItem,
    pub tracks: Vec<PlaylistItem>,
    pub playlists: Vec<PlaylistSearchItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct LyricLine {
    pub timestamp_ms: i64,
    pub text: String,
    pub romanized_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct LyricsData {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub has_lyrics: bool,
    pub is_synced: bool,
    pub detected_language: Option<String>,
    pub lines: Vec<LyricLine>,
    pub plain_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FirebaseUserInfo {
    #[serde(default)]
    pub local_id: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub id_token: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub expiry_timestamp: i64,
    #[serde(default = "default_true")]
    pub remember_me: bool,
    #[serde(default)]
    pub avatar_base64: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CloudMusicPayload {
    #[serde(default)]
    pub playlists: Vec<PlaylistItem>,
    #[serde(default)]
    pub saved_tracks: Vec<PlaylistItem>,
    #[serde(default)]
    pub history: Vec<PlaylistItem>,
    #[serde(default)]
    pub deleted_history_ids: Vec<String>,
    #[serde(default)]
    pub favorites: Vec<PlaylistItem>,
    #[serde(default)]
    pub collections: Vec<UserPlaylist>,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AppSettings {
    pub auto_clean_temp_on_exit: bool,
    pub lyrics_delay_offset_ms: i32,
    pub lyrics_romanization_mode: i32,
    pub lyrics_font_size_level: i32,
    pub artwork_display_mode: i32,
    pub is_maximized_mode: bool,
    pub volume: f32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_clean_temp_on_exit: false,
            lyrics_delay_offset_ms: 0,
            lyrics_romanization_mode: 1,
            lyrics_font_size_level: 1,
            artwork_display_mode: 0,
            is_maximized_mode: false,
            volume: 1.0,
        }
    }
}
