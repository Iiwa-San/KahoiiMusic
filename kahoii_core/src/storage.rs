use crate::models::{AppSettings, PlaylistItem, UserPlaylist};
use crate::paths;
use crate::{emit_event, RUNTIME};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiskTrackJson {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    duration: i32,
    #[serde(default, alias = "artist")]
    author: String,
}

impl From<&PlaylistItem> for DiskTrackJson {
    fn from(t: &PlaylistItem) -> Self {
        Self {
            id: t.id.clone(),
            title: t.title.clone(),
            duration: t.duration_seconds,
            author: t.author.clone(),
        }
    }
}

impl From<DiskTrackJson> for PlaylistItem {
    fn from(d: DiskTrackJson) -> Self {
        Self {
            id: d.id,
            title: d.title,
            author: d.author,
            duration_seconds: d.duration,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiskSettingsJson {
    #[serde(default)]
    auto_clean_temp_on_exit: bool,
    #[serde(default)]
    lyrics_delay_offset_ms: i32,
    #[serde(default = "default_one")]
    lyrics_romanization_mode: i32,
    #[serde(default)]
    artwork_display_mode: i32,
    #[serde(default)]
    is_maximized_mode: bool,
    #[serde(default = "default_one")]
    lyrics_font_size_level: i32,
    #[serde(default = "default_vol")]
    volume: f32,
}

fn default_one() -> i32 {
    1
}
fn default_vol() -> f32 {
    1.0
}

impl From<&AppSettings> for DiskSettingsJson {
    fn from(s: &AppSettings) -> Self {
        Self {
            auto_clean_temp_on_exit: s.auto_clean_temp_on_exit,
            lyrics_delay_offset_ms: s.lyrics_delay_offset_ms,
            lyrics_romanization_mode: s.lyrics_romanization_mode,
            artwork_display_mode: s.artwork_display_mode,
            is_maximized_mode: s.is_maximized_mode,
            lyrics_font_size_level: s.lyrics_font_size_level,
            volume: s.volume,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskPlaylistJson {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    created: serde_json::Value,
    #[serde(default)]
    items: Vec<DiskTrackJson>,
}

struct StorageState {
    initialized: bool,
    logged_in: bool,
    settings: AppSettings,
    history: Vec<PlaylistItem>,
    deleted_history_ids: Vec<String>,
    favorites: Vec<PlaylistItem>,
    playlists: Vec<UserPlaylist>,
    saved_tracks: Vec<PlaylistItem>,
}

impl Default for StorageState {
    fn default() -> Self {
        Self {
            initialized: false,
            logged_in: false,
            settings: AppSettings::default(),
            history: Vec::new(),
            deleted_history_ids: Vec::new(),
            favorites: Vec::new(),
            playlists: Vec::new(),
            saved_tracks: Vec::new(),
        }
    }
}

static STATE: Lazy<Mutex<StorageState>> = Lazy::new(|| Mutex::new(StorageState::default()));
static ACTIVE_SAVING_COUNT: AtomicI32 = AtomicI32::new(0);
static ACTIVE_DOWNLOAD_PID: Lazy<Mutex<Option<u32>>> = Lazy::new(|| Mutex::new(None));

fn eq_ci(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn is_valid_title(t: &str) -> bool {
    let tr = t.trim();
    !tr.is_empty() && tr != "None" && tr != "NA" && !tr.starts_with("Bài ")
}

fn migrate_legacy_file(legacy_name: &str, target: &Path) {
    if target.exists() {
        return;
    }
    let legacy = paths::roaming_app_data().join("KahoiiMusic").join(legacy_name);
    if legacy.exists() {
        let _ = fs::copy(legacy, target);
    }
}

pub fn ensure_loaded(is_logged_in: bool) {
    let mut st = STATE.lock();
    st.logged_in = is_logged_in;
    if st.initialized {
        return;
    }
    st.initialized = true;
    paths::ensure_directories_exist();

    migrate_legacy_file("history.json", &paths::history_json_file());
    migrate_legacy_file("settings.json", &paths::settings_json_file());
    migrate_legacy_file("favorites.json", &paths::favorites_json_file());

    st.settings = load_settings_from_disk();
    if is_logged_in {
        st.deleted_history_ids = load_deleted_history_from_disk();
        st.history = load_history_from_disk(&st.deleted_history_ids);
    } else {
        st.deleted_history_ids.clear();
        st.history.clear();
    }
    st.favorites = load_tracks_from_disk(&paths::favorites_json_file());
    st.playlists = load_playlists_from_disk();
    st.saved_tracks = load_tracks_from_disk(&paths::saved_json_file());
    cleanup_legacy_mp4();
}

pub fn set_auth_logged_in(is_logged_in: bool) {
    let mut st = STATE.lock();
    st.logged_in = is_logged_in;
    if is_logged_in {
        st.deleted_history_ids = load_deleted_history_from_disk();
        st.history = load_history_from_disk(&st.deleted_history_ids);
    } else {
        st.history.clear();
        st.deleted_history_ids.clear();
    }
    drop(st);
    emit_event("history_changed", "{}");
}

fn load_settings_from_disk() -> AppSettings {
    let file = paths::settings_json_file();
    if let Ok(text) = fs::read_to_string(file) {
        if let Ok(d) = serde_json::from_str::<DiskSettingsJson>(&text) {
            return AppSettings {
                auto_clean_temp_on_exit: d.auto_clean_temp_on_exit,
                lyrics_delay_offset_ms: d.lyrics_delay_offset_ms,
                lyrics_romanization_mode: d.lyrics_romanization_mode,
                lyrics_font_size_level: d.lyrics_font_size_level.clamp(0, 2),
                artwork_display_mode: d.artwork_display_mode,
                is_maximized_mode: d.is_maximized_mode,
                volume: d.volume.clamp(0.0, 1.0),
            };
        }
    }
    AppSettings {
        auto_clean_temp_on_exit: true,
        ..AppSettings::default()
    }
}

fn save_settings_to_disk(s: &AppSettings) {
    paths::ensure_directories_exist();
    let d = DiskSettingsJson::from(s);
    if let Ok(json) = serde_json::to_string_pretty(&d) {
        let _ = fs::write(paths::settings_json_file(), json);
    }
}

pub fn get_settings() -> AppSettings {
    let logged = STATE.lock().logged_in;
    ensure_loaded(logged);
    STATE.lock().settings.clone()
}

pub fn update_settings(next: AppSettings, notify: bool) {
    let logged = STATE.lock().logged_in;
    ensure_loaded(logged);
    {
        let mut st = STATE.lock();
        let mut clamped = next;
        clamped.lyrics_font_size_level = clamped.lyrics_font_size_level.clamp(0, 2);
        clamped.volume = clamped.volume.clamp(0.0, 1.0);
        st.settings = clamped.clone();
        save_settings_to_disk(&st.settings);
    }
    if notify {
        emit_event("settings_changed", "{}");
    }
}

fn load_deleted_history_from_disk() -> Vec<String> {
    if let Ok(text) = fs::read_to_string(paths::deleted_history_json_file()) {
        if let Ok(vec) = serde_json::from_str::<Vec<String>>(&text) {
            return vec.into_iter().filter(|s| !s.trim().is_empty()).collect();
        }
    }
    Vec::new()
}

fn save_deleted_history_to_disk(st: &StorageState) {
    if !st.logged_in {
        return;
    }
    paths::ensure_directories_exist();
    if let Ok(json) = serde_json::to_string_pretty(&st.deleted_history_ids) {
        let _ = fs::write(paths::deleted_history_json_file(), json);
    }
}

fn trim_deleted_history(ids: &mut Vec<String>) {
    if ids.len() > 500 {
        let start = ids.len() - 500;
        *ids = ids.split_off(start);
    }
}

fn load_tracks_from_disk(path: &Path) -> Vec<PlaylistItem> {
    if let Ok(text) = fs::read_to_string(path) {
        if let Ok(items) = serde_json::from_str::<Vec<DiskTrackJson>>(&text) {
            return items
                .into_iter()
                .filter(|x| !x.id.trim().is_empty())
                .map(PlaylistItem::from)
                .collect();
        }
    }
    Vec::new()
}

fn save_tracks_to_disk(path: &Path, items: &[PlaylistItem]) {
    paths::ensure_directories_exist();
    let disk: Vec<DiskTrackJson> = items.iter().map(DiskTrackJson::from).collect();
    if let Ok(json) = serde_json::to_string_pretty(&disk) {
        let _ = fs::write(path, json);
    }
}

fn load_history_from_disk(deleted_ids: &[String]) -> Vec<PlaylistItem> {
    load_tracks_from_disk(&paths::history_json_file())
        .into_iter()
        .filter(|it| !deleted_ids.iter().any(|d| eq_ci(d, &it.id)))
        .collect()
}

// ---------- History ----------

pub fn history_get() -> Vec<PlaylistItem> {
    let st = STATE.lock();
    if !st.logged_in {
        return Vec::new();
    }
    st.history.clone()
}

pub fn history_get_deleted_ids() -> Vec<String> {
    STATE.lock().deleted_history_ids.clone()
}

pub fn history_add_track(item: PlaylistItem) {
    if item.id.trim().is_empty() {
        return;
    }
    let changed;
    {
        let mut st = STATE.lock();
        if !st.logged_in {
            return;
        }
        let had_del = st.deleted_history_ids.iter().any(|d| eq_ci(d, &item.id));
        if had_del {
            st.deleted_history_ids.retain(|d| !eq_ci(d, &item.id));
            save_deleted_history_to_disk(&st);
        }

        if let Some(pos) = st.history.iter().position(|x| eq_ci(&x.id, &item.id)) {
            let mut existing = st.history.remove(pos);
            if is_valid_title(&item.title) {
                existing.title = item.title;
            }
            if !item.author.trim().is_empty() {
                existing.author = item.author;
            }
            if item.duration_seconds > 0 {
                existing.duration_seconds = item.duration_seconds;
            }
            st.history.insert(0, existing);
            changed = true;
        } else {
            st.history.insert(0, item);
            changed = true;
        }

        if st.history.len() > 500 {
            st.history.truncate(500);
        }
        if changed {
            save_tracks_to_disk(&paths::history_json_file(), &st.history);
        }
    }
    if changed {
        emit_event("history_changed", "{}");
    }
}

pub fn history_update_track(id: &str, title: Option<&str>, author: Option<&str>, duration: Option<i32>) {
    if id.trim().is_empty() {
        return;
    }
    let mut changed = false;
    {
        let mut st = STATE.lock();
        if let Some(m) = st.history.iter_mut().find(|x| eq_ci(&x.id, id)) {
            if let Some(t) = title {
                if is_valid_title(t) && m.title != t {
                    m.title = t.to_owned();
                    changed = true;
                }
            }
            if let Some(a) = author {
                if !a.trim().is_empty() && m.author != a {
                    m.author = a.to_owned();
                    changed = true;
                }
            }
            if let Some(d) = duration {
                if d > 0 && (m.duration_seconds <= 0 || m.duration_seconds != d) {
                    m.duration_seconds = d;
                    changed = true;
                }
            }
            if changed && st.logged_in {
                save_tracks_to_disk(&paths::history_json_file(), &st.history);
            }
        }
    }
    if changed {
        emit_event("history_changed", "{}");
    }
}

pub fn history_remove_track(id: &str, protected_ids: &[String]) {
    if id.trim().is_empty() {
        return;
    }
    let mut changed = false;
    {
        let mut st = STATE.lock();
        if !st.deleted_history_ids.iter().any(|d| eq_ci(d, id)) {
            st.deleted_history_ids.push(id.to_owned());
            trim_deleted_history(&mut st.deleted_history_ids);
            save_deleted_history_to_disk(&st);
        }
        let before = st.history.len();
        st.history.retain(|x| !eq_ci(&x.id, id));
        if st.history.len() != before {
            changed = true;
            if st.logged_in {
                save_tracks_to_disk(&paths::history_json_file(), &st.history);
            }
        }
    }
    if changed {
        delete_cached_audio_for_track(id, protected_ids);
        emit_event("history_changed", "{}");
    }
}

pub fn history_clear(except_video_id: Option<&str>) {
    {
        let mut st = STATE.lock();
        let ex = except_video_id.filter(|s| !s.trim().is_empty());
        let to_del: Vec<String> = st
            .history
            .iter()
            .filter(|it| !it.id.trim().is_empty() && ex.map(|e| !eq_ci(&it.id, e)).unwrap_or(true))
            .map(|it| it.id.clone())
            .collect();
        for id in to_del {
            if !st.deleted_history_ids.iter().any(|d| eq_ci(d, &id)) {
                st.deleted_history_ids.push(id);
            }
        }
        trim_deleted_history(&mut st.deleted_history_ids);
        save_deleted_history_to_disk(&st);

        if let Some(e) = ex {
            st.history.retain(|x| eq_ci(&x.id, e));
        } else {
            st.history.clear();
        }
        if st.logged_in {
            save_tracks_to_disk(&paths::history_json_file(), &st.history);
        }
    }
    clean_non_history_temp_files(true, &[]);
    emit_event("history_changed", "{}");
}

pub fn history_merge(cloud_history: &[PlaylistItem], cloud_deleted_ids: &[String]) {
    let mut changed = false;
    {
        let mut st = STATE.lock();
        if !st.logged_in {
            return;
        }
        for id in cloud_deleted_ids {
            if !id.trim().is_empty() && !st.deleted_history_ids.iter().any(|d| eq_ci(d, id)) {
                st.deleted_history_ids.push(id.clone());
                changed = true;
            }
        }
        if changed {
            trim_deleted_history(&mut st.deleted_history_ids);
            save_deleted_history_to_disk(&st);
        }

        let before = st.history.len();
        let del = st.deleted_history_ids.clone();
        st.history.retain(|x| !del.iter().any(|d| eq_ci(d, &x.id)));
        if st.history.len() != before {
            changed = true;
        }

        for tr in cloud_history {
            if tr.id.trim().is_empty() {
                continue;
            }
            if st.deleted_history_ids.iter().any(|d| eq_ci(d, &tr.id)) {
                continue;
            }
            if !st.history.iter().any(|x| eq_ci(&x.id, &tr.id)) {
                st.history.push(tr.clone());
                changed = true;
            }
        }

        if st.history.len() > 500 {
            st.history.truncate(500);
            changed = true;
        }
        if changed {
            save_tracks_to_disk(&paths::history_json_file(), &st.history);
        }
    }
    if changed {
        emit_event("history_changed", "{}");
    }
}

pub fn delete_cached_audio_for_track(id: &str, protected_ids: &[String]) {
    if id.trim().is_empty() {
        return;
    }
    if protected_ids.iter().any(|p| eq_ci(p, id)) {
        return;
    }
    if saved_is_track_saved(id) {
        return;
    }
    for dir in [paths::temp_audio_dir(), paths::temp_thumb_dir()] {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    if eq_ci(stem, id) {
                        let _ = fs::remove_file(path);
                    }
                }
            }
        }
    }
}

pub fn clean_non_history_temp_files(force_clean_all: bool, protected_audio_ids: &[String]) {
    let (history_ids, auto_clean) = {
        let st = STATE.lock();
        let set: HashSet<String> = st.history.iter().map(|x| x.id.to_ascii_lowercase()).collect();
        (set, st.settings.auto_clean_temp_on_exit)
    };
    let clean_all = force_clean_all || auto_clean;

    // Clean temp thumbs not in history
    if let Ok(entries) = fs::read_dir(paths::temp_thumb_dir()) {
        for entry in entries.flatten() {
            let p = entry.path();
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            if clean_all || !history_ids.contains(&stem) {
                let _ = fs::remove_file(p);
            }
        }
    }

    // Clean temp audio not in protected_audio_ids (or all if clean_all)
    if let Ok(entries) = fs::read_dir(paths::temp_audio_dir()) {
        for entry in entries.flatten() {
            let p = entry.path();
            let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if eq_ci(fname, "yt-dlp.exe") {
                continue;
            }
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if clean_all || !protected_audio_ids.iter().any(|id| eq_ci(id, stem)) {
                let _ = fs::remove_file(p);
            }
        }
    }
}

// ---------- Favorites ----------

pub fn favorites_get() -> Vec<PlaylistItem> {
    STATE.lock().favorites.clone()
}

pub fn favorites_is_favorite(id: &str) -> bool {
    if id.trim().is_empty() {
        return false;
    }
    STATE.lock().favorites.iter().any(|x| eq_ci(&x.id, id))
}

pub fn favorites_toggle(item: PlaylistItem) -> bool {
    if item.id.trim().is_empty() {
        return false;
    }
    let vid = item.id.clone();
    let is_now;
    {
        let mut st = STATE.lock();
        if let Some(pos) = st.favorites.iter().position(|x| eq_ci(&x.id, &item.id)) {
            st.favorites.remove(pos);
            is_now = false;
        } else {
            let mut clean = item;
            if !is_valid_title(&clean.title) {
                clean.title = "Bài hát".to_owned();
            }
            st.favorites.insert(0, clean);
            is_now = true;
        }
        save_tracks_to_disk(&paths::favorites_json_file(), &st.favorites);
    }
    emit_event("favorites_changed", "{}");
    crate::ytm_sync::on_local_favorite_changed(&vid, is_now);
    is_now
}

pub fn favorites_add(item: PlaylistItem) {
    if item.id.trim().is_empty() {
        return;
    }
    let vid = item.id.clone();
    {
        let mut st = STATE.lock();
        if let Some(pos) = st.favorites.iter().position(|x| eq_ci(&x.id, &item.id)) {
            let mut existing = st.favorites.remove(pos);
            if is_valid_title(&item.title) {
                existing.title = item.title;
            }
            if !item.author.trim().is_empty() {
                existing.author = item.author;
            }
            if item.duration_seconds > 0 {
                existing.duration_seconds = item.duration_seconds;
            }
            st.favorites.insert(0, existing);
        } else {
            let mut clean = item;
            if !is_valid_title(&clean.title) {
                clean.title = "Bài hát".to_owned();
            }
            st.favorites.insert(0, clean);
        }
        save_tracks_to_disk(&paths::favorites_json_file(), &st.favorites);
    }
    emit_event("favorites_changed", "{}");
    crate::ytm_sync::on_local_favorite_changed(&vid, true);
}

pub fn favorites_remove(id: &str) {
    if id.trim().is_empty() {
        return;
    }
    let removed;
    {
        let mut st = STATE.lock();
        let before = st.favorites.len();
        st.favorites.retain(|x| !eq_ci(&x.id, id));
        removed = st.favorites.len() != before;
        if removed {
            save_tracks_to_disk(&paths::favorites_json_file(), &st.favorites);
        }
    }
    if removed {
        emit_event("favorites_changed", "{}");
        crate::ytm_sync::on_local_favorite_changed(id, false);
    }
}

pub fn favorites_clear() {
    {
        let mut st = STATE.lock();
        st.favorites.clear();
        save_tracks_to_disk(&paths::favorites_json_file(), &st.favorites);
    }
    emit_event("favorites_changed", "{}");
}

pub fn favorites_merge(cloud: &[PlaylistItem]) {
    let mut changed = false;
    {
        let mut st = STATE.lock();
        for tr in cloud {
            if tr.id.trim().is_empty() {
                continue;
            }
            if !st.favorites.iter().any(|x| eq_ci(&x.id, &tr.id)) {
                let mut clean = tr.clone();
                if !is_valid_title(&clean.title) {
                    clean.title = "Bài hát".to_owned();
                }
                st.favorites.push(clean);
                changed = true;
            }
        }
        if changed {
            save_tracks_to_disk(&paths::favorites_json_file(), &st.favorites);
        }
    }
    if changed {
        emit_event("favorites_changed", "{}");
    }
}

pub fn favorites_reload() {
    {
        let mut st = STATE.lock();
        st.favorites = load_tracks_from_disk(&paths::favorites_json_file());
    }
    emit_event("favorites_changed", "{}");
}

// ---------- Playlists ----------

fn parse_created_ms(val: &serde_json::Value) -> i64 {
    match val {
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if i > 100_000_000_000 {
                    i
                } else {
                    i * 1000
                }
            } else {
                chrono::Utc::now().timestamp_millis()
            }
        }
        serde_json::Value::String(s) => {
            if let Ok(ms) = s.trim().parse::<i64>() {
                if ms > 100_000_000_000 {
                    ms
                } else {
                    ms * 1000
                }
            } else if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s.trim()) {
                dt.timestamp_millis()
            } else {
                chrono::Utc::now().timestamp_millis()
            }
        }
        _ => chrono::Utc::now().timestamp_millis(),
    }
}

fn load_playlists_from_disk() -> Vec<UserPlaylist> {
    if let Ok(text) = fs::read_to_string(paths::playlists_json_file()) {
        if let Ok(list) = serde_json::from_str::<Vec<DiskPlaylistJson>>(&text) {
            return list
                .into_iter()
                .map(|d| UserPlaylist {
                    id: if d.id.trim().is_empty() {
                        Uuid::new_v4().simple().to_string()
                    } else {
                        d.id
                    },
                    name: if d.name.trim().is_empty() {
                        "Playlist".to_owned()
                    } else {
                        d.name
                    },
                    created_at: parse_created_ms(&d.created),
                    items: d
                        .items
                        .into_iter()
                        .filter(|x| !x.id.trim().is_empty())
                        .map(PlaylistItem::from)
                        .collect(),
                })
                .collect();
        }
    }
    Vec::new()
}

fn save_playlists_to_disk(list: &[UserPlaylist]) {
    paths::ensure_directories_exist();
    let disk: Vec<DiskPlaylistJson> = list
        .iter()
        .map(|p| {
            let iso = chrono::DateTime::from_timestamp_millis(p.created_at)
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
            DiskPlaylistJson {
                id: p.id.clone(),
                name: p.name.clone(),
                created: serde_json::Value::String(iso),
                items: p.items.iter().map(DiskTrackJson::from).collect(),
            }
        })
        .collect();
    if let Ok(json) = serde_json::to_string_pretty(&disk) {
        let _ = fs::write(paths::playlists_json_file(), json);
    }
}

pub fn playlists_get() -> Vec<UserPlaylist> {
    STATE.lock().playlists.clone()
}

pub fn playlists_save(name: &str, items: Vec<PlaylistItem>) -> UserPlaylist {
    let trimmed = if name.trim().is_empty() {
        format!("Playlist {}", chrono::Local::now().format("%d/%m/%Y %H:%M"))
    } else {
        name.trim().to_owned()
    };

    let result;
    {
        let mut st = STATE.lock();
        if let Some(existing) = st.playlists.iter_mut().find(|p| eq_ci(p.name.trim(), &trimmed)) {
            for it in items {
                if !it.id.trim().is_empty() && !existing.items.iter().any(|x| eq_ci(&x.id, &it.id)) {
                    existing.items.push(it);
                }
            }
            result = existing.clone();
        } else {
            let mut unique = Vec::new();
            for it in items {
                if !it.id.trim().is_empty() && !unique.iter().any(|x: &PlaylistItem| eq_ci(&x.id, &it.id)) {
                    unique.push(it);
                }
            }
            let pl = UserPlaylist {
                id: Uuid::new_v4().simple().to_string(),
                name: trimmed,
                created_at: chrono::Utc::now().timestamp_millis(),
                items: unique,
            };
            st.playlists.insert(0, pl.clone());
            result = pl;
        }
        save_playlists_to_disk(&st.playlists);
    }
    emit_event("playlists_changed", "{}");
    result
}

pub fn playlists_clear_all() {
    {
        let mut st = STATE.lock();
        st.playlists.clear();
        save_playlists_to_disk(&st.playlists);
    }
    emit_event("playlists_changed", "{}");
}

pub fn playlists_delete(id: &str) -> bool {
    if id.trim().is_empty() {
        return false;
    }
    let removed;
    {
        let mut st = STATE.lock();
        let before = st.playlists.len();
        st.playlists.retain(|p| !eq_ci(&p.id, id));
        removed = st.playlists.len() != before;
        if removed {
            save_playlists_to_disk(&st.playlists);
        }
    }
    if removed {
        emit_event("playlists_changed", "{}");
    }
    removed
}

pub fn playlists_rename(id: &str, new_name: &str) -> bool {
    if id.trim().is_empty() || new_name.trim().is_empty() {
        return false;
    }
    let renamed;
    {
        let mut st = STATE.lock();
        if let Some(p) = st.playlists.iter_mut().find(|p| eq_ci(&p.id, id)) {
            p.name = new_name.trim().to_owned();
            save_playlists_to_disk(&st.playlists);
            renamed = true;
        } else {
            renamed = false;
        }
    }
    if renamed {
        emit_event("playlists_changed", "{}");
    }
    renamed
}

pub fn playlists_add_track(playlist_id: &str, item: PlaylistItem) -> bool {
    if playlist_id.trim().is_empty() || item.id.trim().is_empty() {
        return false;
    }
    let vid = item.id.clone();
    let added;
    {
        let mut st = STATE.lock();
        if let Some(p) = st.playlists.iter_mut().find(|p| eq_ci(&p.id, playlist_id)) {
            if !p.items.iter().any(|x| eq_ci(&x.id, &item.id)) {
                p.items.push(item);
                save_playlists_to_disk(&st.playlists);
                added = true;
            } else {
                added = false;
            }
        } else {
            added = false;
        }
    }
    if added {
        emit_event("playlists_changed", "{}");
        crate::ytm_sync::on_local_playlist_track_added(playlist_id, &vid);
    }
    added
}

pub fn playlists_remove_track(playlist_id: &str, video_id: &str) -> bool {
    if playlist_id.trim().is_empty() || video_id.trim().is_empty() {
        return false;
    }
    let removed;
    {
        let mut st = STATE.lock();
        if let Some(p) = st.playlists.iter_mut().find(|p| eq_ci(&p.id, playlist_id)) {
            let before = p.items.len();
            p.items.retain(|x| !eq_ci(&x.id, video_id));
            removed = p.items.len() != before;
            if removed {
                save_playlists_to_disk(&st.playlists);
            }
        } else {
            removed = false;
        }
    }
    if removed {
        emit_event("playlists_changed", "{}");
        crate::ytm_sync::on_local_playlist_track_removed(playlist_id, video_id);
    }
    removed
}

pub fn playlists_add_or_merge(col: UserPlaylist) {
    let mut changed = false;
    {
        let mut st = STATE.lock();
        if let Some(existing) = st
            .playlists
            .iter_mut()
            .find(|p| (!col.id.is_empty() && eq_ci(&p.id, &col.id)) || eq_ci(&p.name, &col.name))
        {
            for it in col.items {
                if !it.id.trim().is_empty() && !existing.items.iter().any(|x| eq_ci(&x.id, &it.id)) {
                    existing.items.push(it);
                    changed = true;
                }
            }
        } else {
            st.playlists.insert(0, col);
            changed = true;
        }
        if changed {
            save_playlists_to_disk(&st.playlists);
        }
    }
    if changed {
        emit_event("playlists_changed", "{}");
    }
}

// ---------- Saved Tracks ----------

fn cleanup_legacy_mp4() {
    for dir in [paths::saved_audio_dir(), paths::temp_audio_dir()] {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()).map(|e| eq_ci(e, "mp4")).unwrap_or(false) {
                    let _ = fs::remove_file(p);
                }
            }
        }
    }
}

pub fn find_saved_audio_file(video_id: &str) -> Option<PathBuf> {
    if video_id.trim().is_empty() {
        return None;
    }
    let legacy = paths::saved_audio_dir().join(format!("{video_id}.mp4"));
    if legacy.exists() {
        let _ = fs::remove_file(legacy);
    }
    for ext in ["webm", "opus", "m4a", "mp3", "aac"] {
        let p = paths::saved_audio_dir().join(format!("{video_id}.{ext}"));
        if let Ok(meta) = fs::metadata(&p) {
            if meta.len() >= 100_000 {
                return Some(p);
            }
        }
    }
    None
}

pub fn find_temp_audio_file(video_id: &str) -> Option<PathBuf> {
    if video_id.trim().is_empty() {
        return None;
    }
    for ext in ["webm", "opus", "m4a", "mp3", "aac"] {
        let p = paths::temp_audio_dir().join(format!("{video_id}.{ext}"));
        if let Ok(meta) = fs::metadata(&p) {
            if meta.len() >= 100_000 {
                return Some(p);
            }
        }
    }
    None
}

pub fn find_saved_thumb_file(video_id: &str) -> Option<PathBuf> {
    if video_id.trim().is_empty() {
        return None;
    }
    let p = paths::saved_thumb_dir().join(format!("{video_id}.jpg"));
    if let Ok(meta) = fs::metadata(&p) {
        if meta.len() > 500 {
            return Some(p);
        }
    }
    None
}

pub fn saved_get() -> Vec<PlaylistItem> {
    STATE.lock().saved_tracks.clone()
}

pub fn saved_is_saving() -> bool {
    ACTIVE_SAVING_COUNT.load(Ordering::SeqCst) > 0
}

pub fn saved_is_in_list(video_id: &str) -> bool {
    if video_id.trim().is_empty() {
        return false;
    }
    STATE.lock().saved_tracks.iter().any(|t| eq_ci(&t.id, video_id))
}

pub fn saved_is_track_saved(video_id: &str) -> bool {
    saved_is_in_list(video_id) && find_saved_audio_file(video_id).is_some()
}

pub fn saved_update_track(video_id: &str, new_title: Option<&str>, new_author: Option<&str>, duration: Option<i32>) {
    if video_id.trim().is_empty() {
        return;
    }
    let mut changed = false;
    {
        let mut st = STATE.lock();
        if let Some(m) = st.saved_tracks.iter_mut().find(|x| eq_ci(&x.id, video_id)) {
            if let Some(t) = new_title {
                if is_valid_title(t) && m.title != t {
                    m.title = t.to_owned();
                    changed = true;
                }
            }
            if let Some(a) = new_author {
                if !a.trim().is_empty() && m.author != a {
                    m.author = a.to_owned();
                    changed = true;
                }
            }
            if let Some(d) = duration {
                if d > 0 && m.duration_seconds <= 0 {
                    m.duration_seconds = d;
                    changed = true;
                }
            }
            if changed {
                save_tracks_to_disk(&paths::saved_json_file(), &st.saved_tracks);
            }
        }
    }
    if changed {
        emit_event("saved_tracks_changed", "{}");
    }
}

pub fn saved_merge(cloud: &[PlaylistItem]) {
    let mut changed = false;
    {
        let mut st = STATE.lock();
        for tr in cloud {
            if tr.id.trim().is_empty() {
                continue;
            }
            if !st.saved_tracks.iter().any(|t| eq_ci(&t.id, &tr.id)) {
                st.saved_tracks.push(tr.clone());
                changed = true;
            }
        }
        if changed {
            save_tracks_to_disk(&paths::saved_json_file(), &st.saved_tracks);
        }
    }
    if changed {
        emit_event("saved_tracks_changed", "{}");
    }
}

pub fn saved_delete(video_id: &str) -> bool {
    if video_id.trim().is_empty() {
        return false;
    }
    let removed;
    {
        let mut st = STATE.lock();
        let before = st.saved_tracks.len();
        st.saved_tracks.retain(|t| !eq_ci(&t.id, video_id));
        removed = st.saved_tracks.len() != before;
        save_tracks_to_disk(&paths::saved_json_file(), &st.saved_tracks);
    }

    if let Some(af) = find_saved_audio_file(video_id) {
        let _ = fs::remove_file(af);
    }
    let _ = fs::remove_file(paths::saved_thumb_dir().join(format!("{video_id}.jpg")));
    let _ = fs::remove_file(paths::saved_lyrics_dir().join(format!("{video_id}.lrc")));
    let _ = fs::remove_file(paths::saved_lyrics_dir().join(format!("{video_id}.txt")));
    let _ = fs::remove_file(paths::saved_lyrics_dir().join(format!("{video_id}_romaji.json")));

    emit_event("saved_tracks_changed", "{}");
    removed
}

pub fn saved_clear_all(except_video_id: Option<&str>) {
    let ex = except_video_id.filter(|s| !s.trim().is_empty());
    for dir in [paths::saved_audio_dir(), paths::saved_thumb_dir()] {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if let (Some(e), Some(stem)) = (ex, p.file_stem().and_then(|s| s.to_str())) {
                    if eq_ci(stem, e) {
                        continue;
                    }
                }
                let _ = fs::remove_file(p);
            }
        }
    }
    {
        let mut st = STATE.lock();
        st.saved_tracks.clear();
        save_tracks_to_disk(&paths::saved_json_file(), &st.saved_tracks);
    }
    emit_event("saved_tracks_changed", "{}");
}

pub fn find_yt_dlp() -> Option<PathBuf> {
    let base = paths::base_directory();
    let temp_ytdlp = paths::temp_dir().join("yt-dlp.exe");
    let candidates = [
        base.join("yt-dlp.exe"),
        temp_ytdlp,
        base.join("..").join("yt-dlp.exe"),
        base.join("..").join("..").join("yt-dlp.exe"),
        base.join("..").join("bin").join("Release").join("yt-dlp.exe"),
        base.join("..").join("bin").join("Debug").join("yt-dlp.exe"),
        base.join("..").join("..").join("bin").join("Release").join("yt-dlp.exe"),
        paths::data_root().join("yt-dlp.exe"),
        paths::saved_dir().join("yt-dlp.exe"),
    ];
    for c in candidates {
        if c.exists() {
            return Some(c);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join("yt-dlp.exe");
            if cand.exists() {
                return Some(cand);
            }
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let winget = PathBuf::from(local).join(r"Microsoft\WinGet\Links\yt-dlp.exe");
        if winget.exists() {
            return Some(winget);
        }
    }
    None
}

pub fn saved_cancel_downloads() {
    if let Some(pid) = ACTIVE_DOWNLOAD_PID.lock().take() {
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output();
    }
}

pub fn saved_save_track_async(item: PlaylistItem, request_id: String) {
    if item.id.trim().is_empty() {
        emit_event(
            "save_track_done",
            &serde_json::json!({ "requestId": request_id, "success": false, "message": "Thông tin bài hát không hợp lệ." }).to_string(),
        );
        return;
    }

    if saved_is_track_saved(&item.id) {
        let msg = format!(
            "Bài hát '{}' đã có sẵn trong mục Đã tải!",
            if item.title.is_empty() { &item.id } else { &item.title }
        );
        emit_event(
            "save_track_done",
            &serde_json::json!({ "requestId": request_id, "success": true, "message": msg }).to_string(),
        );
        return;
    }

    ACTIVE_SAVING_COUNT.fetch_add(1, Ordering::SeqCst);
    RUNTIME.spawn(async move {
        let result = save_track_inner(item).await;
        ACTIVE_SAVING_COUNT.fetch_sub(1, Ordering::SeqCst);
        emit_event(
            "save_track_done",
            &serde_json::json!({
                "requestId": request_id,
                "success": result.0,
                "message": result.1
            })
            .to_string(),
        );
    });
}

async fn save_track_inner(item: PlaylistItem) -> (bool, String) {
    paths::ensure_directories_exist();
    let video_id = item.id.clone();

    if let Some(existing_temp) = find_temp_audio_file(&video_id) {
        let ext = existing_temp.extension().and_then(|e| e.to_str()).unwrap_or("webm");
        let dest = paths::saved_audio_dir().join(format!("{video_id}.{ext}"));
        let _ = fs::copy(&existing_temp, &dest);
    } else if let Some(ytdlp) = find_yt_dlp() {
        let out_tpl = format!("{}\\%(id)s.%(ext)s", paths::saved_audio_dir().to_string_lossy());
        let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
        let mut cmd = tokio::process::Command::new(ytdlp);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.current_dir(paths::saved_audio_dir()).args([
            "-f",
            "bestaudio[ext=webm]/bestaudio[ext=m4a]/bestaudio/best",
            "-N",
            "4",
            "--no-playlist",
            "--no-progress",
            "--no-mtime",
            "--no-warnings",
            "--no-check-certificates",
            "--retries",
            "3",
            "--fragment-retries",
            "3",
            "--socket-timeout",
            "20",
            "--force-ipv4",
            "-o",
            &out_tpl,
            &watch_url,
        ]);
        if let Ok(mut child) = cmd.spawn() {
            *ACTIVE_DOWNLOAD_PID.lock() = child.id();
            let _ = tokio::time::timeout(std::time::Duration::from_secs(120), child.wait()).await;
            *ACTIVE_DOWNLOAD_PID.lock() = None;
        }
    } else {
        return (false, "Không tìm thấy công cụ tải yt-dlp.".to_owned());
    }

    // Download thumbnail
    let dest_thumb = paths::saved_thumb_dir().join(format!("{video_id}.jpg"));
    let src_temp_thumb = paths::temp_thumb_dir().join(format!("{video_id}.jpg"));
    let mut thumb_saved = false;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .ok();
    if let Some(c) = &client {
        for url in [
            format!("https://img.youtube.com/vi/{video_id}/maxresdefault.jpg"),
            format!("https://i.ytimg.com/vi/{video_id}/hq720.jpg"),
            format!("https://img.youtube.com/vi/{video_id}/sddefault.jpg"),
            format!("https://img.youtube.com/vi/{video_id}/hqdefault.jpg"),
        ] {
            if let Ok(resp) = c.get(&url).send().await {
                if resp.status().is_success() {
                    if let Ok(bytes) = resp.bytes().await {
                        if bytes.len() > 2000 {
                            if let Ok(mut f) = fs::File::create(&dest_thumb) {
                                let _ = f.write_all(&bytes);
                                thumb_saved = true;
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    if !thumb_saved && src_temp_thumb.exists() {
        thumb_saved = fs::copy(&src_temp_thumb, &dest_thumb).is_ok();
    }
    if !thumb_saved {
        if let Some(c) = &client {
            if let Ok(resp) = c.get(format!("https://img.youtube.com/vi/{video_id}/default.jpg")).send().await {
                if let Ok(bytes) = resp.bytes().await {
                    let _ = fs::write(&dest_thumb, &bytes);
                }
            }
        }
    }

    if find_saved_audio_file(&video_id).is_none() {
        let _ = fs::remove_file(&dest_thumb);
        return (false, "Không thể lưu tệp âm thanh.".to_owned());
    }

    {
        let mut st = STATE.lock();
        st.saved_tracks.retain(|t| !eq_ci(&t.id, &video_id));
        st.saved_tracks.insert(0, item.clone());
        save_tracks_to_disk(&paths::saved_json_file(), &st.saved_tracks);
    }
    emit_event("saved_tracks_changed", "{}");
    crate::lyrics::prefetch_lyrics(
        item.id.clone(),
        item.title.clone(),
        item.author.clone(),
        item.duration_seconds,
    );
    (true, "Đã lưu bài hát vào mục Đã tải!".to_owned())
}
