use crate::audio_engine::{self, SHARED};
use crate::models::{LoopMode, PlaylistItem};
use crate::{emit_event, paths, storage, RUNTIME};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(i32)]
pub enum ActiveQueueSource {
    Playlist = 0,
    History = 1,
    Saved = 2,
    Favorites = 3,
    Collection = 4,
}

impl Default for ActiveQueueSource {
    fn default() -> Self {
        ActiveQueueSource::Playlist
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct PlayerSnapshot {
    pub has_track: bool,
    pub is_playing: bool,
    pub is_loading: bool,
    pub is_downloading_or_preloading: bool,
    pub current_video_id: String,
    pub current_title: String,
    pub current_author: String,
    pub current_playlist_id: String,
    pub current_playlist_title: String,
    pub current_playlist_index: i32,
    pub has_playlist: bool,
    pub has_session_playlist: bool,
    pub can_play_next: bool,
    pub can_play_previous: bool,
    pub loop_mode: i32,
    pub is_looping: bool,
    pub is_playing_from_history: bool,
    pub queue_source: i32,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub progress: f32,
    pub volume: f32,
}

struct PlayerState {
    session_playlist: Vec<PlaylistItem>,
    playlist: Vec<PlaylistItem>,
    current_index: i32,
    current_playlist_id: String,
    current_playlist_title: String,
    queue_source: ActiveQueueSource,
    is_playing_from_history: bool,
    loop_mode: LoopMode,
    shuffle_played: Vec<usize>,
    current_video_id: String,
    current_title: String,
    current_author: String,
    volume: f32,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            session_playlist: Vec::new(),
            playlist: Vec::new(),
            current_index: -1,
            current_playlist_id: String::new(),
            current_playlist_title: String::new(),
            queue_source: ActiveQueueSource::Playlist,
            is_playing_from_history: false,
            loop_mode: LoopMode::Off,
            shuffle_played: Vec::new(),
            current_video_id: String::new(),
            current_title: String::new(),
            current_author: String::new(),
            volume: 1.0,
        }
    }
}

static STATE: Lazy<Mutex<PlayerState>> = Lazy::new(|| Mutex::new(PlayerState::default()));
static LOAD_GEN: AtomicU64 = AtomicU64::new(0);
static DEBOUNCE_GEN: AtomicU64 = AtomicU64::new(0);
static IS_LOADING: AtomicBool = AtomicBool::new(false);
static ACTIVE_DL_PID: Lazy<Mutex<Option<u32>>> = Lazy::new(|| Mutex::new(None));
static PRELOAD_PID: Lazy<Mutex<Option<u32>>> = Lazy::new(|| Mutex::new(None));
static PRELOAD_VID: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));
static PRELOAD_GEN: AtomicU64 = AtomicU64::new(0);
static PRELOAD_RUNNING: AtomicBool = AtomicBool::new(false);
static PRELOAD_NOTIFY: Lazy<tokio::sync::Notify> = Lazy::new(tokio::sync::Notify::new);
const VISIONOS_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";

#[derive(Debug, Clone)]
struct ResolvedAudio {
    url: String,
    user_agent: String,
    content_length: u64,
    ext: String,
    title: String,
    author: String,
    duration_seconds: i32,
    expires_at: Instant,
}

static STREAM_URL_CACHE: Lazy<Mutex<std::collections::HashMap<String, ResolvedAudio>>> =
    Lazy::new(|| Mutex::new(std::collections::HashMap::new()));
static VISITOR_CACHE: Lazy<Mutex<Option<(String, i64, Instant)>>> = Lazy::new(|| Mutex::new(None));
static LAST_STREAM_FALLBACK: Lazy<Mutex<Option<(u64, String, String)>>> = Lazy::new(|| Mutex::new(None));

static HTTP_CLIENT: Lazy<reqwest::Client> = Lazy::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .pool_max_idle_per_host(16)
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .build()
        .expect("player reqwest client")
});

static WS_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
static TOPIC_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\s*-\s*Topic$").unwrap());
static VEVO_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\s*VEVO$").unwrap());
static VID_11_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[a-zA-Z0-9_-]{11}$").unwrap());
static YOUTU_BE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"youtu\.be/([a-zA-Z0-9_-]{11})").unwrap());
static YT_LONG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:v=|embed/|shorts/|live/)([a-zA-Z0-9_-]{11})").unwrap());
static YT_V_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[?&]v=([a-zA-Z0-9_-]{11})").unwrap());
static YT_LIST_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[?&]list=([a-zA-Z0-9_-]+)").unwrap());

const MAX_CACHE_BYTES: u64 = 3 * 1024 * 1024 * 1024;
const MAX_CACHE_FILES: usize = 150;

pub fn clean_display_title(title: &str) -> String {
    if title.trim().is_empty() {
        return String::new();
    }
    let normalized: String = title
        .nfkc()
        .filter(|&c| {
            let u = c as u32;
            u <= 0xFFFF
                && !(0xFE00..=0xFE0F).contains(&u)
                && u != 0x200D
                && u != 0x200B
                && u != 0xFEFF
        })
        .collect();
    let res = WS_RE.replace_all(&normalized, " ").trim().to_owned();
    if res.is_empty() {
        title.trim().to_owned()
    } else {
        res
    }
}

pub fn clean_author(author: &str) -> String {
    if author.trim().is_empty() {
        return String::new();
    }
    let s = TOPIC_RE.replace_all(author.trim(), "");
    let s = VEVO_RE.replace_all(&s, "");
    s.trim().to_owned()
}

pub fn extract_video_id(url: &str) -> Option<String> {
    let u = url.trim();
    if u.is_empty() {
        return None;
    }
    if u.len() == 11 && VID_11_RE.is_match(u) {
        return Some(u.to_owned());
    }
    if let Some(c) = YOUTU_BE_RE.captures(u) {
        return Some(c[1].to_owned());
    }
    if let Some(c) = YT_LONG_RE.captures(u) {
        return Some(c[1].to_owned());
    }
    if let Some(c) = YT_V_RE.captures(u) {
        return Some(c[1].to_owned());
    }
    None
}

pub fn extract_list_id(url: &str) -> Option<String> {
    YT_LIST_RE.captures(url.trim()).map(|c| c[1].to_owned())
}

fn is_placeholder_title(t: &str) -> bool {
    let tr = t.trim();
    tr.is_empty()
        || tr == "None"
        || tr == "NA"
        || tr.starts_with("Đang nạp")
        || tr.starts_with("Đang tải")
}

fn sync_smtc_metadata() {
    let (vid, title, author, dur_ms) = {
        let st = STATE.lock();
        (
            st.current_video_id.clone(),
            st.current_title.clone(),
            st.current_author.clone(),
            SHARED.duration_ms.load(Ordering::Relaxed),
        )
    };
    if vid.trim().is_empty() && title.trim().is_empty() {
        return;
    }
    let thumb = if !vid.is_empty() {
        storage::find_saved_thumb_file(&vid)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("https://img.youtube.com/vi/{vid}/hqdefault.jpg"))
    } else {
        String::new()
    };
    crate::smtc::update_metadata(&title, &author, &thumb, dur_ms);
}

pub fn sync_smtc_playback_state() {
    let snap = get_snapshot();
    crate::smtc::update_playback_state(
        snap.has_track,
        snap.is_playing,
        snap.can_play_next,
        snap.can_play_previous,
        snap.position_ms,
        snap.duration_ms,
    );
}

fn raise_status(msg: Option<&str>) {
    emit_event("audio_status", &serde_json::json!({ "message": msg }).to_string());
}

fn raise_title(title: &str) {
    let clean = clean_display_title(title);
    STATE.lock().current_title = clean.clone();
    emit_event("audio_title", &serde_json::json!({ "title": clean }).to_string());
    sync_smtc_metadata();
}

fn raise_author(author: &str) {
    STATE.lock().current_author = author.to_owned();
    emit_event("audio_author", &serde_json::json!({ "author": author }).to_string());
    sync_smtc_metadata();
}

fn raise_thumbnail(thumb: &str) {
    emit_event("audio_thumbnail", &serde_json::json!({ "url": thumb }).to_string());
}

fn raise_state_changed() {
    emit_event("audio_state_changed", "{}");
    sync_smtc_playback_state();
}

fn raise_playlist_loaded(items: &[PlaylistItem]) {
    if let Ok(json) = serde_json::to_string(items) {
        emit_event("audio_playlist_loaded", &json);
    }
}

fn raise_playlist_index(idx: i32) {
    emit_event("audio_playlist_index", &serde_json::json!({ "index": idx }).to_string());
}

pub fn get_snapshot() -> PlayerSnapshot {
    let st = STATE.lock();
    let has_pl = !st.playlist.is_empty();
    let can_next = if !has_pl {
        false
    } else if matches!(st.loop_mode, LoopMode::Shuffle | LoopMode::All) {
        true
    } else {
        (st.current_index + 1) < (st.playlist.len() as i32)
    };
    let can_prev = if !has_pl {
        false
    } else if matches!(st.loop_mode, LoopMode::Shuffle | LoopMode::All) {
        true
    } else {
        st.current_index > 0
    };
    let dur = SHARED.duration_ms.load(Ordering::Relaxed);
    let pos = SHARED.position_ms.load(Ordering::Relaxed).min(if dur > 0 { dur } else { i64::MAX });
    let prog = if dur > 0 {
        ((pos as f64) / (dur as f64)).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    PlayerSnapshot {
        has_track: SHARED.has_track.load(Ordering::Relaxed),
        is_playing: SHARED.is_playing.load(Ordering::Relaxed),
        is_loading: IS_LOADING.load(Ordering::Relaxed),
        is_downloading_or_preloading: ACTIVE_DL_PID.lock().is_some()
            || PRELOAD_PID.lock().is_some()
            || PRELOAD_RUNNING.load(Ordering::Relaxed),
        current_video_id: st.current_video_id.clone(),
        current_title: st.current_title.clone(),
        current_author: st.current_author.clone(),
        current_playlist_id: st.current_playlist_id.clone(),
        current_playlist_title: st.current_playlist_title.clone(),
        current_playlist_index: st.current_index,
        has_playlist: has_pl,
        has_session_playlist: !st.session_playlist.is_empty(),
        can_play_next: can_next,
        can_play_previous: can_prev,
        loop_mode: st.loop_mode as i32,
        is_looping: st.loop_mode != LoopMode::Off,
        is_playing_from_history: st.is_playing_from_history,
        queue_source: st.queue_source as i32,
        position_ms: pos,
        duration_ms: dur,
        progress: prog,
        volume: st.volume,
    }
}

pub fn get_playlist() -> Vec<PlaylistItem> {
    STATE.lock().playlist.clone()
}

pub fn get_session_playlist() -> Vec<PlaylistItem> {
    STATE.lock().session_playlist.clone()
}

pub fn set_volume(vol: f32) {
    let v = vol.clamp(0.0, 1.0);
    STATE.lock().volume = v;
    audio_engine::set_volume(v);
}

pub fn set_loop_mode(mode: LoopMode) {
    let mut st = STATE.lock();
    st.loop_mode = mode;
    if mode == LoopMode::Shuffle {
        st.shuffle_played.clear();
        let cur_i = st.current_index as usize;
        if st.current_index >= 0 && cur_i < st.playlist.len() {
            st.shuffle_played.push(cur_i);
        }
    }
    audio_engine::set_loop_one(mode == LoopMode::One);
}

pub fn get_protected_track_ids() -> Vec<String> {
    let st = STATE.lock();
    let mut set = HashSet::new();
    if !st.current_video_id.is_empty() {
        set.insert(st.current_video_id.clone());
    }
    if let Some(pv) = PRELOAD_VID.lock().clone() {
        set.insert(pv);
    }
    for x in &st.session_playlist {
        if !x.id.is_empty() {
            set.insert(x.id.clone());
        }
    }
    for x in &st.playlist {
        if !x.id.is_empty() {
            set.insert(x.id.clone());
        }
    }
    set.into_iter().collect()
}

pub fn clean_unused_temp_audio(current_active_file: Option<&str>) {
    let protected: HashSet<String> = get_protected_track_ids()
        .into_iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    if let Ok(entries) = fs::read_dir(paths::temp_audio_dir()) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Some(cur) = current_active_file {
                if p.to_string_lossy().eq_ignore_ascii_case(cur) {
                    continue;
                }
            }
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            if !matches!(
                ext.as_str(),
                "webm" | "m4a" | "mp3" | "opus" | "aac" | "mp4" | "part" | "ytdl" | "tmp"
            ) {
                continue;
            }
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            if protected.contains(&stem) || storage::saved_is_track_saved(&stem) {
                continue;
            }
            let _ = fs::remove_file(p);
        }
    }
}

pub fn maintain_cache(current_active_file: Option<&str>) {
    let dir = paths::temp_audio_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total_size: u64 = 0;

    for entry in entries.flatten() {
        let p = entry.path();
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        let Ok(meta) = fs::metadata(&p) else {
            continue;
        };
        let mod_t = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if matches!(ext.as_str(), "webm" | "m4a" | "mp3" | "opus" | "aac" | "mp4") {
            let len = meta.len();
            total_size += len;
            files.push((p, len, mod_t));
        } else if matches!(ext.as_str(), "part" | "ytdl" | "tmp" | "temp") {
            if SystemTime::now().duration_since(mod_t).map(|d| d.as_secs() > 300).unwrap_or(false) {
                let _ = fs::remove_file(p);
            }
        }
    }

    if total_size <= MAX_CACHE_BYTES && files.len() <= MAX_CACHE_FILES {
        return;
    }

    files.sort_by_key(|x| x.2);
    let mut count = files.len();
    let preload_vid = PRELOAD_VID.lock().clone();

    for (p, len, _) in files {
        if total_size <= (MAX_CACHE_BYTES * 3) / 4 && count <= MAX_CACHE_FILES.saturating_sub(5) {
            break;
        }
        if let Some(cur) = current_active_file {
            if p.to_string_lossy().eq_ignore_ascii_case(cur) {
                continue;
            }
        }
        if let Some(ref pv) = preload_vid {
            if p.file_name().and_then(|s| s.to_str()).map(|n| n.to_ascii_lowercase().starts_with(&pv.to_ascii_lowercase())).unwrap_or(false) {
                continue;
            }
        }
        if fs::remove_file(&p).is_ok() {
            total_size = total_size.saturating_sub(len);
            count = count.saturating_sub(1);
        }
    }
}

fn kill_pid(lock: &Mutex<Option<u32>>) {
    if let Some(pid) = lock.lock().take() {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("taskkill")
                .creation_flags(0x08000000)
                .args(["/F", "/PID", &pid.to_string()])
                .spawn();
        }
        #[cfg(not(windows))]
        {
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/PID", &pid.to_string()])
                .spawn();
        }
    }
}

fn cancel_active_download() {
    kill_pid(&ACTIVE_DL_PID);
}

fn cancel_preload() {
    PRELOAD_GEN.fetch_add(1, Ordering::SeqCst);
    kill_pid(&PRELOAD_PID);
    *PRELOAD_VID.lock() = None;
    PRELOAD_RUNNING.store(false, Ordering::SeqCst);
    PRELOAD_NOTIFY.notify_waiters();
}

pub fn warmup_stream_resolver() {
    RUNTIME.spawn(async {
        let _ = get_visitor_data_and_sts().await;
    });
}

fn next_queue_candidates(max_count: usize) -> Vec<String> {
    let st = STATE.lock();
    if st.playlist.is_empty() || st.current_index < 0 {
        return Vec::new();
    }
    let len = st.playlist.len();
    let cur = st.current_index as usize;
    let mut out = Vec::new();
    for step in 1..=max_count.min(len) {
        let next_idx = if cur + step < len {
            cur + step
        } else if st.loop_mode == LoopMode::All {
            (cur + step) % len
        } else {
            break;
        };
        if next_idx == cur {
            continue;
        }
        let vid = st.playlist[next_idx].id.clone();
        if !vid.trim().is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(&vid)) {
            out.push(vid);
        }
    }
    out
}

fn schedule_preload_ahead() {
    let my_gen = PRELOAD_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    kill_pid(&PRELOAD_PID);
    *PRELOAD_VID.lock() = None;

    RUNTIME.spawn(async move {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if PRELOAD_GEN.load(Ordering::SeqCst) != my_gen {
            return;
        }
        let targets = next_queue_candidates(3);
        if targets.is_empty() {
            return;
        }

        for vid in targets {
            if PRELOAD_GEN.load(Ordering::SeqCst) != my_gen {
                return;
            }
            if find_cached_audio_file(&vid).is_some() {
                continue;
            }

            PRELOAD_RUNNING.store(true, Ordering::SeqCst);
            *PRELOAD_VID.lock() = Some(vid.clone());

            let fast_ok = fast_download_track_by_id(&vid, None, Some(my_gen)).await.is_some();

            if !fast_ok && PRELOAD_GEN.load(Ordering::SeqCst) == my_gen {
                if let Some(ytdlp) = storage::find_yt_dlp() {
                    let out_tpl = format!("{}\\%(id)s.%(ext)s", paths::temp_audio_dir().to_string_lossy());
                    let watch_url = format!("https://www.youtube.com/watch?v={vid}");
                    let mut cmd = tokio::process::Command::new(&ytdlp);
                    #[cfg(windows)]
                    {
                        cmd.creation_flags(0x08000000);
                    }
                    cmd.current_dir(paths::temp_audio_dir()).args([
                        "-f",
                        "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio/best",
                        "-N",
                        "4",
                        "--no-playlist",
                        "--no-progress",
                        "--no-mtime",
                        "--no-warnings",
                        "--no-check-certificates",
                        "--retries",
                        "2",
                        "--fragment-retries",
                        "2",
                        "--socket-timeout",
                        "20",
                        "--force-ipv4",
                        "-o",
                        &out_tpl,
                        &watch_url,
                    ]);
                    if let Ok(mut child) = cmd.spawn() {
                        *PRELOAD_PID.lock() = child.id();
                        let _ = tokio::time::timeout(Duration::from_secs(120), child.wait()).await;
                        *PRELOAD_PID.lock() = None;
                    }
                }
            }
            *PRELOAD_VID.lock() = None;
            PRELOAD_RUNNING.store(false, Ordering::SeqCst);
            PRELOAD_NOTIFY.notify_waiters();
        }
    });
}

fn find_cached_audio_file(video_id: &str) -> Option<PathBuf> {
    storage::find_saved_audio_file(video_id).or_else(|| storage::find_temp_audio_file(video_id))
}

fn clean_partial_files(video_id: &str) {
    if video_id.trim().is_empty() {
        return;
    }
    if let Ok(entries) = fs::read_dir(paths::temp_audio_dir()) {
        for entry in entries.flatten() {
            let p = entry.path();
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if !name.to_ascii_lowercase().starts_with(&video_id.to_ascii_lowercase()) {
                continue;
            }
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            let small = fs::metadata(&p).map(|m| m.len() < 100_000).unwrap_or(true);
            if matches!(ext.as_str(), "part" | "ytdl" | "temp" | "tmp") || name.contains(".part") || small {
                let _ = fs::remove_file(p);
            }
        }
    }
}

fn find_most_recent_audio_file() -> Option<PathBuf> {
    let mut best: Option<(PathBuf, SystemTime)> = None;
    if let Ok(entries) = fs::read_dir(paths::temp_audio_dir()) {
        for entry in entries.flatten() {
            let p = entry.path();
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            if !matches!(ext.as_str(), "webm" | "m4a" | "mp3" | "opus" | "aac" | "ogg") {
                continue;
            }
            if let Ok(meta) = fs::metadata(&p) {
                if meta.len() >= 100_000 {
                    let mod_t = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    if best.as_ref().map(|b| mod_t > b.1).unwrap_or(true) {
                        best = Some((p, mod_t));
                    }
                }
            }
        }
    }
    best.map(|x| x.0)
}

async fn fetch_oembed_meta(video_id: &str) -> Option<(String, String)> {
    let url = format!(
        "https://www.youtube.com/oembed?url=https://www.youtube.com/watch?v={video_id}&format=json"
    );
    let resp = HTTP_CLIENT.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val = resp.json::<Value>().await.ok()?;
    let title = val["title"]
        .as_str()
        .map(clean_display_title)
        .unwrap_or_default();
    let author = val["author_name"]
        .as_str()
        .map(clean_author)
        .unwrap_or_default();
    Some((title, author))
}

pub fn ensure_track_title_resolved(video_id: String) {
    if video_id.trim().is_empty() {
        return;
    }
    RUNTIME.spawn(async move {
        if let Some((t, a)) = fetch_oembed_meta(&video_id).await {
            let mut pl_changed = false;
            let is_cur;
            {
                let mut st = STATE.lock();
                is_cur = st.current_video_id.eq_ignore_ascii_case(&video_id);
                if !t.is_empty() {
                    if let Some(it) = st.playlist.iter_mut().find(|x| x.id.eq_ignore_ascii_case(&video_id)) {
                        if is_placeholder_title(&it.title) || it.title != t {
                            it.title = t.clone();
                            pl_changed = true;
                        }
                    }
                    if let Some(it) = st.session_playlist.iter_mut().find(|x| x.id.eq_ignore_ascii_case(&video_id)) {
                        it.title = t.clone();
                    }
                }
                if !a.is_empty() {
                    if let Some(it) = st.playlist.iter_mut().find(|x| x.id.eq_ignore_ascii_case(&video_id)) {
                        if it.author.trim().is_empty() {
                            it.author = a.clone();
                            pl_changed = true;
                        }
                    }
                    if let Some(it) = st.session_playlist.iter_mut().find(|x| x.id.eq_ignore_ascii_case(&video_id)) {
                        if it.author.trim().is_empty() {
                            it.author = a.clone();
                        }
                    }
                }
            }
            if is_cur {
                if !t.is_empty() {
                    raise_title(&t);
                }
                if !a.is_empty() {
                    raise_author(&a);
                }
            }
            storage::history_update_track(
                &video_id,
                if t.is_empty() { None } else { Some(&t) },
                if a.is_empty() { None } else { Some(&a) },
                None,
            );
            storage::saved_update_track(
                &video_id,
                if t.is_empty() { None } else { Some(&t) },
                if a.is_empty() { None } else { Some(&a) },
                None,
            );
            if pl_changed {
                let pl = get_playlist();
                raise_playlist_loaded(&pl);
            }
        }
    });
}

pub fn play() {
    audio_engine::play();
    raise_status(Some(&{
        let t = STATE.lock().current_title.clone();
        if t.is_empty() { "Đang phát nhạc".into() } else { t }
    }));
}

pub fn pause() {
    audio_engine::pause();
}

pub fn toggle_play_pause() {
    if SHARED.is_playing.load(Ordering::Relaxed) {
        pause();
    } else {
        play();
    }
}

pub fn stop_and_clear() {
    LOAD_GEN.fetch_add(1, Ordering::SeqCst);
    DEBOUNCE_GEN.fetch_add(1, Ordering::SeqCst);
    cancel_active_download();
    cancel_preload();
    audio_engine::stop();
    crate::smtc::clear();
    {
        let mut st = STATE.lock();
        st.current_video_id.clear();
        st.current_title.clear();
        st.current_author.clear();
    }
    IS_LOADING.store(false, Ordering::Relaxed);
    maintain_cache(None);
    raise_state_changed();
    raise_title("");
    raise_status(None);
}

pub fn seek_normalized(progress: f32) {
    let dur = SHARED.duration_ms.load(Ordering::Relaxed);
    if dur > 0 && progress.is_finite() {
        let clamped = progress.clamp(0.0, 1.0);
        let target = ((dur as f64) * (clamped as f64)) as i64;
        audio_engine::seek_ms(target);
    }
}

pub fn seek_ms(ms: i64) {
    audio_engine::seek_ms(ms);
}

pub fn load_and_play(input: String, preserve_queue_source: bool) {
    let trimmed = input.trim().to_owned();
    if trimmed.is_empty() {
        return;
    }
    DEBOUNCE_GEN.fetch_add(1, Ordering::SeqCst);
    let my_gen = LOAD_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    SHARED.generation.store(my_gen, Ordering::SeqCst);

    if !preserve_queue_source {
        let mut st = STATE.lock();
        st.is_playing_from_history = false;
        st.queue_source = ActiveQueueSource::Playlist;
    }
    IS_LOADING.store(true, Ordering::Relaxed);
    raise_status(Some("Đang tìm bài hát..."));

    RUNTIME.spawn(async move {
        if LOAD_GEN.load(Ordering::SeqCst) != my_gen {
            return;
        }
        let mut video_id = extract_video_id(&trimmed).unwrap_or_default();
        let list_id = extract_list_id(&trimmed).unwrap_or_default();

        if !list_id.is_empty() {
            let cur_pl_id = STATE.lock().current_playlist_id.clone();
            if !cur_pl_id.eq_ignore_ascii_case(&list_id) {
                load_playlist_async(trimmed.clone(), Some(video_id.clone()), video_id.is_empty());
                if video_id.is_empty() {
                    return;
                }
            }
        }

        if !video_id.is_empty() {
            let (is_new, mut r_title, mut r_author) = {
                let mut st = STATE.lock();
                let is_new = !st.current_video_id.eq_ignore_ascii_case(&video_id);
                st.current_video_id = video_id.clone();
                let mut rt = String::new();
                let mut ra = String::new();
                if let Some(idx) = st.playlist.iter().position(|x| x.id.eq_ignore_ascii_case(&video_id)) {
                    st.current_index = idx as i32;
                    if !is_placeholder_title(&st.playlist[idx].title) {
                        rt = st.playlist[idx].title.clone();
                    }
                    ra = st.playlist[idx].author.clone();
                } else if list_id.is_empty() {
                    st.current_index = -1;
                }
                (is_new, rt, ra)
            };

            let cur_idx = STATE.lock().current_index;
            raise_playlist_index(cur_idx);

            if is_placeholder_title(&r_title) {
                if let Some(m) = storage::history_get().into_iter().find(|x| x.id.eq_ignore_ascii_case(&video_id)) {
                    if !is_placeholder_title(&m.title) {
                        r_title = m.title;
                    }
                    if r_author.trim().is_empty() {
                        r_author = m.author;
                    }
                }
            }
            if is_placeholder_title(&r_title) {
                if let Some(m) = storage::saved_get().into_iter().find(|x| x.id.eq_ignore_ascii_case(&video_id)) {
                    if !is_placeholder_title(&m.title) {
                        r_title = m.title;
                    }
                    if r_author.trim().is_empty() {
                        r_author = m.author;
                    }
                }
            }

            if is_new || !r_title.trim().is_empty() {
                raise_title(&r_title);
            }
            if is_new || !r_author.trim().is_empty() {
                raise_author(&r_author);
            }

            let thumb = storage::find_saved_thumb_file(&video_id)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| format!("https://img.youtube.com/vi/{video_id}/hqdefault.jpg"));
            raise_thumbnail(&thumb);

            if is_placeholder_title(&r_title) || r_author.trim().is_empty() {
                ensure_track_title_resolved(video_id.clone());
            }
        }

        cancel_active_download();

        let mut audio_path = if !video_id.is_empty() {
            find_cached_audio_file(&video_id)
        } else {
            None
        };

        if audio_path.is_none() && !video_id.is_empty() {
            let pre_same = PRELOAD_VID
                .lock()
                .as_ref()
                .map(|p| p.eq_ignore_ascii_case(&video_id))
                .unwrap_or(false)
                && (PRELOAD_RUNNING.load(Ordering::SeqCst) || PRELOAD_PID.lock().is_some());
            if pre_same {
                raise_status(Some("Đang nạp âm thanh..."));
                let _ = tokio::time::timeout(Duration::from_secs(20), PRELOAD_NOTIFY.notified()).await;
                if LOAD_GEN.load(Ordering::SeqCst) != my_gen {
                    return;
                }
                audio_path = find_cached_audio_file(&video_id);
            } else {
                cancel_preload();
            }
        }

        if audio_path.is_none() {
            paths::ensure_directories_exist();
            let target_arg = if !video_id.is_empty() {
                format!("https://www.youtube.com/watch?v={video_id}")
            } else {
                format!("ytsearch1:{trimmed}")
            };

            if !video_id.is_empty() {
                raise_status(Some("Đang nạp nhanh âm thanh..."));
                audio_path = fast_download_track_by_id(&video_id, Some(my_gen), None).await;
                if LOAD_GEN.load(Ordering::SeqCst) != my_gen {
                    return;
                }
            }

            if audio_path.is_none() {
                let Some(ytdlp) = storage::find_yt_dlp() else {
                    IS_LOADING.store(false, Ordering::Relaxed);
                    raise_status(Some("Lỗi: Không tìm thấy yt-dlp."));
                    return;
                };
                audio_path = download_via_ytdlp_async(&ytdlp, &mut video_id, &target_arg, my_gen).await;
            }
        }

        if LOAD_GEN.load(Ordering::SeqCst) != my_gen {
            return;
        }
        let Some(final_path) = audio_path else {
            IS_LOADING.store(false, Ordering::Relaxed);
            raise_status(Some("Không thể tải audio từ YouTube."));
            return;
        };

        let path_str = final_path.to_string_lossy().into_owned();
        audio_engine::load_and_play_file(&path_str, my_gen);
        IS_LOADING.store(false, Ordering::Relaxed);

        tokio::task::spawn_blocking(move || {
            maintain_cache(Some(&path_str));
        });
        schedule_preload_ahead();
    });
}

async fn get_visitor_data_and_sts() -> (String, i64) {
    let sts = chrono::Utc::now().timestamp() / 86400;
    {
        let cache = VISITOR_CACHE.lock();
        if let Some((ref vd, c_sts, exp)) = *cache {
            if Instant::now() < exp && !vd.is_empty() {
                return (vd.clone(), c_sts);
            }
        }
    }

    let payload = serde_json::json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20240101.01.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });
    if let Ok(resp) = HTTP_CLIENT
        .post("https://www.youtube.com/youtubei/v1/visitor_id")
        .json(&payload)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(raw_vd) = val.pointer("/responseContext/visitorData").and_then(|x| x.as_str()) {
                    let decoded = urlencoding::decode(raw_vd)
                        .map(|c| c.into_owned())
                        .unwrap_or_else(|_| raw_vd.to_owned());
                    if !decoded.trim().is_empty() {
                        *VISITOR_CACHE.lock() = Some((decoded.clone(), sts, Instant::now() + Duration::from_secs(3300)));
                        return (decoded, sts);
                    }
                }
            }
        }
    }

    (
        "CgtOOTF5Rk5IZllJYyiw_vnXBjIKCgJWThIEGgAg".to_owned(),
        sts.max(20775),
    )
}

async fn resolve_fast_audio_stream(video_id: &str) -> Option<ResolvedAudio> {
    {
        let cache = STREAM_URL_CACHE.lock();
        if let Some(entry) = cache.get(video_id) {
            if Instant::now() < entry.expires_at {
                return Some(entry.clone());
            }
        }
    }

    let (visitor_data, sts) = get_visitor_data_and_sts().await;
    let payload = serde_json::json!({
        "context": {
            "client": {
                "clientName": "VISIONOS",
                "clientVersion": "1.02",
                "deviceMake": "Apple",
                "deviceModel": "RealityDevice17,1",
                "userAgent": VISIONOS_UA,
                "osName": "visionOS",
                "osVersion": "26.5.23O471",
                "hl": "en",
                "timeZone": "UTC",
                "utcOffsetMinutes": 0
            }
        },
        "videoId": video_id,
        "playbackContext": {
            "contentPlaybackContext": {
                "html5Preference": "HTML5_PREF_WANTS",
                "signatureTimestamp": sts
            }
        },
        "contentCheckOk": true,
        "racyCheckOk": true
    });

    let resp = HTTP_CLIENT
        .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header("User-Agent", VISIONOS_UA)
        .header("X-Youtube-Client-Name", "101")
        .header("X-Youtube-Client-Version", "1.02")
        .header("Origin", "https://www.youtube.com")
        .header("X-Goog-Visitor-Id", &visitor_data)
        .json(&payload)
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }
    let val = resp.json::<Value>().await.ok()?;
    if val.pointer("/playabilityStatus/status").and_then(|x| x.as_str()) != Some("OK") {
        return None;
    }

    let title = val
        .pointer("/videoDetails/title")
        .and_then(|x| x.as_str())
        .map(clean_display_title)
        .unwrap_or_default();
    let author = val
        .pointer("/videoDetails/author")
        .and_then(|x| x.as_str())
        .map(clean_author)
        .unwrap_or_default();
    let duration_seconds = val
        .pointer("/videoDetails/lengthSeconds")
        .and_then(|x| x.as_str())
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(0);

    let formats = val.pointer("/streamingData/adaptiveFormats").and_then(|x| x.as_array())?;
    let mut best_m4a: Option<(u64, String, u64)> = None;
    let mut best_any: Option<(u64, String, u64, String)> = None;

    for f in formats {
        let Some(url) = f.get("url").and_then(|x| x.as_str()) else {
            continue;
        };
        let mime = f.get("mimeType").and_then(|x| x.as_str()).unwrap_or("");
        if !mime.starts_with("audio/") {
            continue;
        }
        let bitrate = f.get("bitrate").and_then(|x| x.as_u64()).unwrap_or(0);
        let content_length = f
            .get("contentLength")
            .and_then(|x| x.as_str())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);

        if mime.contains("mp4") {
            if best_m4a.as_ref().map(|b| bitrate > b.0).unwrap_or(true) {
                best_m4a = Some((bitrate, url.to_owned(), content_length));
            }
        } else {
            let ext = if mime.contains("webm") { "webm" } else { "m4a" };
            if best_any.as_ref().map(|b| bitrate > b.0).unwrap_or(true) {
                best_any = Some((bitrate, url.to_owned(), content_length, ext.to_owned()));
            }
        }
    }

    let (url, content_length, ext) = if let Some((_, u, cl)) = best_m4a {
        (u, cl, "m4a".to_owned())
    } else if let Some((_, u, cl, e)) = best_any {
        (u, cl, e)
    } else {
        return None;
    };

    let resolved = ResolvedAudio {
        url,
        user_agent: VISIONOS_UA.to_owned(),
        content_length,
        ext,
        title,
        author,
        duration_seconds,
        expires_at: Instant::now() + Duration::from_secs(7200),
    };
    STREAM_URL_CACHE.lock().insert(video_id.to_owned(), resolved.clone());
    Some(resolved)
}

async fn download_range_chunk(url: &str, ua: &str, start: u64, end: u64) -> Option<Vec<u8>> {
    let sep = if url.contains('?') { '&' } else { '?' };
    let ranged_url = format!("{url}{sep}range={start}-{end}");
    for _ in 0..2 {
        if let Ok(resp) = HTTP_CLIENT
            .get(&ranged_url)
            .header("User-Agent", ua)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(bytes) = resp.bytes().await {
                    if !bytes.is_empty() {
                        return Some(bytes.to_vec());
                    }
                }
            }
        }
    }
    None
}

async fn fast_range_download_to_cache(
    video_id: &str,
    resolved: &ResolvedAudio,
    check_load_gen: Option<u64>,
    check_preload_gen: Option<u64>,
) -> Option<PathBuf> {
    if let Some(existing) = find_cached_audio_file(video_id) {
        return Some(existing);
    }
    let cl = resolved.content_length;
    if cl < 8192 || cl > 60 * 1024 * 1024 {
        return None;
    }

    paths::ensure_directories_exist();
    let final_path = paths::temp_audio_dir().join(format!("{video_id}.{}", resolved.ext));
    let part_path = paths::temp_audio_dir().join(format!("{video_id}.{}.part", chrono::Utc::now().timestamp_subsec_nanos()));

    let chunk_size: u64 = 1_572_864; // 1.5 MB parallel chunks
    let mut ranges = Vec::new();
    let mut off = 0u64;
    while off < cl {
        let end = (off + chunk_size - 1).min(cl - 1);
        ranges.push((off, end));
        off = end + 1;
    }

    let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
    let mut handles = Vec::with_capacity(ranges.len());
    for (idx, (start, end)) in ranges.into_iter().enumerate() {
        let url = resolved.url.clone();
        let ua = resolved.user_agent.clone();
        let sem_c = sem.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem_c.acquire().await.ok()?;
            if let Some(lg) = check_load_gen {
                if LOAD_GEN.load(Ordering::SeqCst) != lg {
                    return None;
                }
            }
            if let Some(pg) = check_preload_gen {
                if PRELOAD_GEN.load(Ordering::SeqCst) != pg {
                    return None;
                }
            }
            let data = download_range_chunk(&url, &ua, start, end).await?;
            Some((idx, data))
        }));
    }

    let mut ordered_chunks: Vec<Option<Vec<u8>>> = vec![None; handles.len()];
    for h in handles {
        let Ok(Some((idx, data))) = h.await else {
            return None;
        };
        ordered_chunks[idx] = Some(data);
    }

    if let Some(lg) = check_load_gen {
        if LOAD_GEN.load(Ordering::SeqCst) != lg {
            return None;
        }
    }
    if let Some(pg) = check_preload_gen {
        if PRELOAD_GEN.load(Ordering::SeqCst) != pg {
            return None;
        }
    }

    let mut total_written = 0u64;
    {
        use std::io::Write;
        let Ok(mut f) = fs::File::create(&part_path) else {
            return None;
        };
        for chunk_opt in ordered_chunks {
            let Some(chunk) = chunk_opt else {
                let _ = fs::remove_file(&part_path);
                return None;
            };
            total_written += chunk.len() as u64;
            if f.write_all(&chunk).is_err() {
                let _ = fs::remove_file(&part_path);
                return None;
            }
        }
    }

    if total_written != cl {
        let _ = fs::remove_file(&part_path);
        return None;
    }

    let _ = fs::remove_file(&final_path);
    if fs::rename(&part_path, &final_path).is_err() {
        if fs::copy(&part_path, &final_path).is_err() {
            let _ = fs::remove_file(&part_path);
            return None;
        }
        let _ = fs::remove_file(&part_path);
    }
    Some(final_path)
}

async fn fast_download_track_by_id(
    video_id: &str,
    check_load_gen: Option<u64>,
    check_preload_gen: Option<u64>,
) -> Option<PathBuf> {
    if let Some(existing) = find_cached_audio_file(video_id) {
        return Some(existing);
    }
    let resolved = resolve_fast_audio_stream(video_id).await?;
    if check_load_gen.map(|g| LOAD_GEN.load(Ordering::SeqCst) == g).unwrap_or(true) && !resolved.title.is_empty() {
        let is_cur = STATE.lock().current_video_id.eq_ignore_ascii_case(video_id);
        if is_cur {
            let cur_title = STATE.lock().current_title.clone();
            if is_placeholder_title(&cur_title) {
                raise_title(&resolved.title);
            }
            let cur_auth = STATE.lock().current_author.clone();
            if cur_auth.trim().is_empty() && !resolved.author.is_empty() {
                raise_author(&resolved.author);
            }
        }
    }
    let _ = resolved.duration_seconds;
    fast_range_download_to_cache(video_id, &resolved, check_load_gen, check_preload_gen).await
}

async fn download_via_ytdlp_async(
    ytdlp: &std::path::Path,
    video_id: &mut String,
    target_arg: &str,
    my_gen: u64,
) -> Option<PathBuf> {
    let mut audio_path: Option<PathBuf> = None;
    for attempt in 1..=3 {
        if LOAD_GEN.load(Ordering::SeqCst) != my_gen {
            return None;
        }
        if attempt > 1 {
            raise_status(Some(&format!("Đang thử lại nạp âm thanh ({attempt}/3)...")));
            tokio::time::sleep(Duration::from_millis(600 * (attempt - 1) as u64)).await;
            if LOAD_GEN.load(Ordering::SeqCst) != my_gen {
                return None;
            }
            clean_partial_files(video_id);
        } else {
            raise_status(Some("Đang tải âm thanh từ YouTube..."));
        }

        let fmt = match attempt {
            1 => "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio/best",
            2 => "bestaudio/best",
            _ => "ba/b",
        };
        let out_tpl = format!("{}\\%(id)s.%(ext)s", paths::temp_audio_dir().to_string_lossy());
        let mut cmd = tokio::process::Command::new(ytdlp);
        #[cfg(windows)]
        {
            cmd.creation_flags(0x08000000);
        }
        cmd.current_dir(paths::temp_audio_dir()).args([
            "-f",
            fmt,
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
            target_arg,
        ]);

        if let Ok(mut child) = cmd.spawn() {
            *ACTIVE_DL_PID.lock() = child.id();
            let _ = tokio::time::timeout(Duration::from_secs(180), child.wait()).await;
            *ACTIVE_DL_PID.lock() = None;
        }

        if LOAD_GEN.load(Ordering::SeqCst) != my_gen {
            return None;
        }

        if !video_id.is_empty() {
            audio_path = find_cached_audio_file(video_id);
        } else if let Some(recent) = find_most_recent_audio_file() {
            let fname = recent.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_owned();
            if fname.len() == 11 {
                *video_id = fname.clone();
                STATE.lock().current_video_id = fname.clone();
                ensure_track_title_resolved(fname.clone());
                raise_thumbnail(&format!("https://img.youtube.com/vi/{fname}/hqdefault.jpg"));
                audio_path = Some(recent);
            }
        }

        if audio_path.is_some() {
            break;
        }
    }
    audio_path
}

fn spawn_background_cache_track(video_id: String, for_gen: u64) {
    RUNTIME.spawn(async move {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        if LOAD_GEN.load(Ordering::SeqCst) != for_gen || find_cached_audio_file(&video_id).is_some() {
            return;
        }
        let Some(ytdlp) = storage::find_yt_dlp() else {
            return;
        };
        let out_tpl = format!("{}\\%(id)s.%(ext)s", paths::temp_audio_dir().to_string_lossy());
        let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
        let mut cmd = tokio::process::Command::new(ytdlp);
        #[cfg(windows)]
        {
            cmd.creation_flags(0x08000000);
        }
        cmd.current_dir(paths::temp_audio_dir()).args([
            "-f",
            "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio/best",
            "-N",
            "4",
            "--no-playlist",
            "--no-progress",
            "--no-mtime",
            "--no-warnings",
            "--no-check-certificates",
            "--retries",
            "2",
            "--socket-timeout",
            "20",
            "--force-ipv4",
            "-o",
            &out_tpl,
            &watch_url,
        ]);
        if let Ok(mut child) = cmd.spawn() {
            let _ = tokio::time::timeout(Duration::from_secs(120), child.wait()).await;
        }
    });
}

pub fn on_stream_open_failed(generation: u64) {
    let fallback = LAST_STREAM_FALLBACK.lock().take();
    let Some((fgen, mut vid, target_arg)) = fallback else {
        return;
    };
    if fgen != generation || LOAD_GEN.load(Ordering::SeqCst) != generation {
        return;
    }
    STREAM_URL_CACHE.lock().remove(&vid);
    IS_LOADING.store(true, Ordering::Relaxed);
    RUNTIME.spawn(async move {
        let Some(ytdlp) = storage::find_yt_dlp() else {
            IS_LOADING.store(false, Ordering::Relaxed);
            return;
        };
        let audio_path = download_via_ytdlp_async(&ytdlp, &mut vid, &target_arg, generation).await;
        if LOAD_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        if let Some(p) = audio_path {
            let ps = p.to_string_lossy().into_owned();
            audio_engine::load_and_play_file(&ps, generation);
            IS_LOADING.store(false, Ordering::Relaxed);
            tokio::task::spawn_blocking(move || maintain_cache(Some(&ps)));
            schedule_preload_ahead();
        } else {
            IS_LOADING.store(false, Ordering::Relaxed);
            raise_status(Some("Không thể tải audio từ YouTube."));
        }
    });
}

pub fn on_crossfade_prepare_needed(for_generation: u64) {
    RUNTIME.spawn(async move {
        if LOAD_GEN.load(Ordering::SeqCst) != for_generation {
            return;
        }
        let next_vid = next_queue_candidates(1).into_iter().next();
        let Some(vid) = next_vid else {
            return;
        };
        if let Some(p) = find_cached_audio_file(&vid) {
            audio_engine::queue_crossfade_file(&p.to_string_lossy(), &vid, for_generation);
            return;
        }
        // Wait briefly if preloader is downloading it, else resolve URL
        let _ = tokio::time::timeout(Duration::from_secs(4), PRELOAD_NOTIFY.notified()).await;
        if LOAD_GEN.load(Ordering::SeqCst) != for_generation {
            return;
        }
        if let Some(p) = find_cached_audio_file(&vid) {
            audio_engine::queue_crossfade_file(&p.to_string_lossy(), &vid, for_generation);
        } else if let Some(p) = fast_download_track_by_id(&vid, Some(for_generation), None).await {
            audio_engine::queue_crossfade_file(&p.to_string_lossy(), &vid, for_generation);
        }
    });
}

pub fn on_crossfade_committed(next_video_id: String, duration_ms: i64, new_generation: u64) {
    LOAD_GEN.store(new_generation, Ordering::SeqCst);
    let dur_sec = (duration_ms / 1000) as i32;
    let (idx, title, author, from_hist) = {
        let mut st = STATE.lock();
        let found_idx = st
            .playlist
            .iter()
            .position(|x| x.id.eq_ignore_ascii_case(&next_video_id));
        if let Some(i) = found_idx {
            st.current_index = i as i32;
            let it = st.playlist[i].clone();
            st.current_video_id = it.id.clone();
            st.current_title = clean_display_title(&it.title);
            st.current_author = clean_author(&it.author);
            if dur_sec > 0 {
                st.playlist[i].duration_seconds = dur_sec;
            }
            (
                i as i32,
                st.current_title.clone(),
                st.current_author.clone(),
                st.is_playing_from_history || st.queue_source == ActiveQueueSource::History,
            )
        } else {
            st.current_video_id = next_video_id.clone();
            (
                st.current_index,
                st.current_title.clone(),
                st.current_author.clone(),
                st.is_playing_from_history || st.queue_source == ActiveQueueSource::History,
            )
        }
    };

    raise_playlist_index(idx);
    let thumb = storage::find_saved_thumb_file(&next_video_id)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("https://img.youtube.com/vi/{next_video_id}/hqdefault.jpg"));
    raise_thumbnail(&thumb);
    raise_title(&title);
    raise_author(&author);
    raise_status(Some(&if title.trim().is_empty() {
        "Đang phát nhạc".to_owned()
    } else {
        title.clone()
    }));
    raise_state_changed();
    emit_event(
        "audio_track_loaded",
        &serde_json::json!({
            "videoId": next_video_id,
            "title": title,
            "author": author,
            "durationMs": duration_ms
        })
        .to_string(),
    );

    if is_placeholder_title(&title) || author.trim().is_empty() {
        ensure_track_title_resolved(next_video_id.clone());
    }
    if !from_hist && !next_video_id.trim().is_empty() {
        storage::history_add_track(PlaylistItem {
            id: next_video_id,
            title,
            author,
            duration_seconds: dur_sec.max(0),
        });
    }
    schedule_preload_ahead();
}

pub fn on_engine_track_ready(generation: u64, duration_ms: i64) {
    if generation != LOAD_GEN.load(Ordering::SeqCst) {
        return;
    }
    let dur_sec = (duration_ms / 1000) as i32;
    let (vid, title, author, from_hist, pl_updated, pl_snapshot) = {
        let mut st = STATE.lock();
        let vid = st.current_video_id.clone();
        let mut updated = false;
        if dur_sec > 0 && !vid.is_empty() {
            if let Some(it) = st.playlist.iter_mut().find(|x| x.id.eq_ignore_ascii_case(&vid)) {
                if it.duration_seconds <= 0 || (it.duration_seconds - dur_sec).abs() > 1 {
                    it.duration_seconds = dur_sec;
                    updated = true;
                }
            }
        }
        if is_placeholder_title(&st.current_title) {
            if let Some(m) = st.playlist.iter().find(|x| x.id.eq_ignore_ascii_case(&vid)) {
                if !is_placeholder_title(&m.title) {
                    st.current_title = m.title.clone();
                }
            }
        }
        (
            vid,
            st.current_title.clone(),
            st.current_author.clone(),
            st.is_playing_from_history || st.queue_source == ActiveQueueSource::History,
            updated,
            st.playlist.clone(),
        )
    };

    if pl_updated {
        raise_playlist_loaded(&pl_snapshot);
    }

    let display = if title.trim().is_empty() {
        "Đang phát nhạc".to_owned()
    } else {
        title.clone()
    };
    raise_status(Some(&display));
    raise_title(&title);
    raise_state_changed();
    emit_event(
        "audio_track_loaded",
        &serde_json::json!({
            "videoId": vid,
            "title": title,
            "author": author,
            "durationMs": duration_ms
        })
        .to_string(),
    );

    if !vid.trim().is_empty() {
        if !from_hist {
            storage::history_add_track(PlaylistItem {
                id: vid,
                title,
                author,
                duration_seconds: dur_sec.max(0),
            });
        } else {
            storage::history_update_track(&vid, Some(&title), None, if dur_sec > 0 { Some(dur_sec) } else { None });
        }
    }
}

pub fn play_track_at_index(index: i32, debounce: bool) {
    let url = {
        let mut st = STATE.lock();
        if index < 0 || (index as usize) >= st.playlist.len() {
            return;
        }
        st.current_index = index;
        let item = st.playlist[index as usize].clone();
        if !item.title.trim().is_empty() {
            st.current_title = clean_display_title(&item.title);
        }
        let mut auth = item.author.clone();
        if auth.trim().is_empty() {
            if let Some(m) = storage::saved_get().into_iter().find(|x| x.id.eq_ignore_ascii_case(&item.id)) {
                auth = m.author;
            }
        }
        if auth.trim().is_empty() {
            if let Some(m) = storage::history_get().into_iter().find(|x| x.id.eq_ignore_ascii_case(&item.id)) {
                auth = m.author;
            }
        }
        st.current_author = auth;
        Some(item)
    };

    let Some(item) = url else {
        return;
    };
    raise_playlist_index(index);
    if !item.title.trim().is_empty() {
        raise_title(&item.title);
    }
    let auth = STATE.lock().current_author.clone();
    raise_author(&auth);

    if !item.id.trim().is_empty() {
        let thumb = storage::find_saved_thumb_file(&item.id)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("https://img.youtube.com/vi/{}/hqdefault.jpg", item.id));
        raise_thumbnail(&thumb);
        if is_placeholder_title(&item.title) || auth.trim().is_empty() {
            ensure_track_title_resolved(item.id.clone());
        }
    }

    let target_url = format!("https://www.youtube.com/watch?v={}", item.id);
    if !debounce {
        load_and_play(target_url, true);
        return;
    }

    let dgen = DEBOUNCE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    RUNTIME.spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        if DEBOUNCE_GEN.load(Ordering::SeqCst) == dgen {
            load_and_play(target_url, true);
        }
    });
}

pub fn play_list(
    items: Vec<PlaylistItem>,
    start_index: i32,
    source: ActiveQueueSource,
    playlist_title: Option<String>,
    playlist_id: Option<String>,
    is_from_history: bool,
) {
    if items.is_empty() {
        return;
    }
    let idx = start_index.clamp(0, (items.len() as i32) - 1);
    {
        let mut st = STATE.lock();
        st.is_playing_from_history = is_from_history;
        st.queue_source = source;
        st.playlist = items.clone();
        st.current_playlist_id = playlist_id.unwrap_or_default();
        if let Some(pt) = playlist_title {
            if !pt.is_empty() {
                st.current_playlist_title = pt;
            }
        }
        st.current_index = idx;
        st.shuffle_played.clear();
        st.shuffle_played.push(idx as usize);
    }
    raise_playlist_loaded(&items);
    raise_playlist_index(idx);
    play_track_at_index(idx, false);
}

pub fn set_playlist(items: Vec<PlaylistItem>, initial_index: i32, playlist_title: Option<String>, playlist_id: Option<String>) {
    if items.is_empty() {
        clear_playlist();
        return;
    }
    let idx = initial_index.clamp(0, (items.len() as i32) - 1);
    {
        let mut st = STATE.lock();
        st.is_playing_from_history = false;
        st.queue_source = ActiveQueueSource::Playlist;
        st.session_playlist = items.clone();
        st.playlist = items.clone();
        st.current_playlist_id = playlist_id.unwrap_or_default();
        st.current_playlist_title = playlist_title.unwrap_or_default();
        st.current_index = idx;
        st.shuffle_played.clear();
        st.shuffle_played.push(idx as usize);
    }
    RUNTIME.spawn_blocking(|| clean_unused_temp_audio(None));
    raise_playlist_loaded(&items);
    raise_playlist_index(idx);
    schedule_preload_ahead();
}

pub fn clear_playlist() {
    {
        let mut st = STATE.lock();
        st.session_playlist.clear();
        if st.queue_source == ActiveQueueSource::Playlist {
            st.playlist.clear();
            st.current_playlist_id.clear();
            st.current_playlist_title.clear();
            st.current_index = -1;
        }
        st.shuffle_played.clear();
    }
    raise_playlist_loaded(&[]);
    raise_playlist_index(-1);
}

pub fn retain_only_current_track() {
    let (pl, idx) = {
        let mut st = STATE.lock();
        if st.current_index >= 0 && (st.current_index as usize) < st.playlist.len() {
            let cur = st.playlist[st.current_index as usize].clone();
            st.playlist = vec![cur];
            st.current_index = 0;
            st.current_playlist_id.clear();
            st.current_playlist_title.clear();
            (st.playlist.clone(), 0)
        } else if !st.current_video_id.is_empty() {
            let cur = PlaylistItem {
                id: st.current_video_id.clone(),
                title: if st.current_title.is_empty() { "Bài hát đang phát".into() } else { st.current_title.clone() },
                author: st.current_author.clone(),
                duration_seconds: (SHARED.duration_ms.load(Ordering::Relaxed) / 1000) as i32,
            };
            st.playlist = vec![cur];
            st.current_index = 0;
            st.current_playlist_id.clear();
            st.current_playlist_title.clear();
            (st.playlist.clone(), 0)
        } else {
            drop(st);
            clear_playlist();
            return;
        }
    };
    raise_playlist_loaded(&pl);
    raise_playlist_index(idx);
}

pub fn play_next(debounce: bool) {
    let (mode, cur, len) = {
        let st = STATE.lock();
        if st.playlist.is_empty() {
            return;
        }
        (st.loop_mode, st.current_index, st.playlist.len() as i32)
    };
    if mode == LoopMode::Shuffle {
        play_random_next(debounce);
        return;
    }
    let mut next = cur + 1;
    if next >= len {
        if mode == LoopMode::All {
            next = 0;
        } else {
            raise_status(Some("Đã hết danh sách phát."));
            return;
        }
    }
    play_track_at_index(next, debounce);
}

pub fn play_random_next(debounce: bool) {
    let next_idx = {
        let mut st = STATE.lock();
        let len = st.playlist.len();
        if len == 0 {
            return;
        }
        if len == 1 {
            0
        } else {
            st.shuffle_played.retain(|&i| i < len);
            let cur = st.current_index as usize;
            if st.current_index >= 0 && cur < len && !st.shuffle_played.contains(&cur) {
                st.shuffle_played.push(cur);
            }
            let mut unplayed: Vec<usize> = (0..len).filter(|i| !st.shuffle_played.contains(i)).collect();
            if unplayed.is_empty() {
                st.shuffle_played.clear();
                unplayed = (0..len).filter(|&i| i != cur).collect();
                if unplayed.is_empty() {
                    unplayed.push((cur + 1) % len);
                }
            }
            let seed = chrono::Utc::now().timestamp_subsec_nanos() as usize;
            let pick = unplayed[seed % unplayed.len()];
            st.shuffle_played.push(pick);
            pick as i32
        }
    };
    play_track_at_index(next_idx, debounce);
}

pub fn play_previous(debounce: bool) {
    let prev_idx = {
        let mut st = STATE.lock();
        if st.playlist.is_empty() {
            audio_engine::seek_ms(0);
            return;
        }
        if st.loop_mode == LoopMode::Shuffle && st.shuffle_played.len() > 1 {
            st.shuffle_played.pop();
            if let Some(&prev) = st.shuffle_played.last() {
                prev as i32
            } else {
                0
            }
        } else {
            let p = st.current_index - 1;
            if p < 0 {
                if matches!(st.loop_mode, LoopMode::All | LoopMode::Shuffle) {
                    (st.playlist.len() as i32) - 1
                } else {
                    audio_engine::seek_ms(0);
                    return;
                }
            } else {
                p
            }
        }
    };
    play_track_at_index(prev_idx, debounce);
}

pub fn add_to_playlist(item: PlaylistItem) {
    if item.id.trim().is_empty() {
        return;
    }
    let snapshot = {
        let mut st = STATE.lock();
        if !st.session_playlist.iter().any(|x| x.id.eq_ignore_ascii_case(&item.id)) {
            st.session_playlist.push(item);
        }
        if st.queue_source == ActiveQueueSource::Playlist {
            st.playlist = st.session_playlist.clone();
        }
        st.session_playlist.clone()
    };
    raise_playlist_loaded(&snapshot);
}

pub fn remove_from_playlist(index: i32) {
    let (snapshot, idx) = {
        let mut st = STATE.lock();
        let i = index as usize;
        if index < 0 || i >= st.session_playlist.len() {
            return;
        }
        st.session_playlist.remove(i);
        if st.queue_source == ActiveQueueSource::Playlist {
            st.playlist = st.session_playlist.clone();
            if st.current_index >= st.playlist.len() as i32 {
                st.current_index = (st.playlist.len() as i32) - 1;
            }
        }
        st.shuffle_played.retain(|&x| x != i);
        for x in &mut st.shuffle_played {
            if *x > i {
                *x -= 1;
            }
        }
        (st.session_playlist.clone(), st.current_index)
    };
    raise_playlist_loaded(&snapshot);
    raise_playlist_index(idx);
}

pub fn remove_track_by_id(track_id: &str) {
    let idx = {
        let st = STATE.lock();
        st.playlist.iter().position(|x| x.id.eq_ignore_ascii_case(track_id)).map(|i| i as i32)
    };
    if let Some(i) = idx {
        remove_from_playlist(i);
        STATE.lock().shuffle_played.clear();
    }
}

pub fn restore_session_playlist(index: i32) {
    let (items, idx) = {
        let mut st = STATE.lock();
        if st.session_playlist.is_empty() {
            return;
        }
        st.is_playing_from_history = false;
        st.queue_source = ActiveQueueSource::Playlist;
        st.playlist = st.session_playlist.clone();
        let clamped = index.clamp(0, (st.playlist.len() as i32) - 1);
        st.current_index = clamped;
        st.shuffle_played.clear();
        st.shuffle_played.push(clamped as usize);
        (st.playlist.clone(), clamped)
    };
    raise_playlist_loaded(&items);
    raise_playlist_index(idx);
    play_track_at_index(idx, false);
}

pub fn enqueue_and_play_track(video_id: String, title: Option<String>, author: Option<String>, duration_seconds: i32, custom_url: Option<String>) {
    if video_id.trim().is_empty() {
        return;
    }
    let clean_t = title.as_deref().map(clean_display_title).filter(|s| !s.is_empty()).unwrap_or_else(|| "Đang tải tên bài hát...".into());
    let clean_a = author.as_deref().map(clean_author).unwrap_or_default();
    let needs_oembed = is_placeholder_title(&clean_t);

    let (snapshot, idx) = {
        let mut st = STATE.lock();
        let idx = if let Some(pos) = st.session_playlist.iter().position(|x| x.id.eq_ignore_ascii_case(&video_id)) {
            if duration_seconds > 0 {
                st.session_playlist[pos].duration_seconds = duration_seconds;
            }
            if !needs_oembed {
                st.session_playlist[pos].title = clean_t;
            }
            if !clean_a.is_empty() {
                st.session_playlist[pos].author = clean_a;
            }
            pos as i32
        } else {
            st.session_playlist.push(PlaylistItem {
                id: video_id.clone(),
                title: clean_t,
                author: clean_a,
                duration_seconds,
            });
            (st.session_playlist.len() as i32) - 1
        };
        st.playlist = st.session_playlist.clone();
        st.current_playlist_id.clear();
        st.current_playlist_title.clear();
        st.current_index = idx;
        (st.session_playlist.clone(), idx)
    };
    raise_playlist_loaded(&snapshot);
    raise_playlist_index(idx);
    if needs_oembed {
        ensure_track_title_resolved(video_id.clone());
    }
    let target = custom_url.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("https://www.youtube.com/watch?v={video_id}"));
    load_and_play(target, false);
}

pub fn load_playlist_async(playlist_url: String, current_video_id: Option<String>, play_first_if_no_video: bool) {
    RUNTIME.spawn(async move {
        let Some(ytdlp) = storage::find_yt_dlp() else {
            raise_status(Some("Lỗi: Không tìm thấy yt-dlp.exe."));
            return;
        };
        let list_id = extract_list_id(&playlist_url).unwrap_or_default();
        let mut target_url = playlist_url.trim().to_owned();
        if list_id.starts_with("PL") || list_id.starts_with("OLAK") {
            target_url = format!("https://www.youtube.com/playlist?list={list_id}");
        } else if !target_url.starts_with("http://") && !target_url.starts_with("https://") {
            target_url = format!("https://{target_url}");
        }

        let mut cmd = tokio::process::Command::new(ytdlp);
        #[cfg(windows)]
        {
            cmd.creation_flags(0x08000000);
        }
        cmd.env("PYTHONIOENCODING", "utf-8")
            .args([
                "--encoding",
                "utf-8",
                "--yes-playlist",
                "--flat-playlist",
                "--print",
                "%(playlist_title)s\t%(id)s\t%(title)s\t%(duration)s\t%(uploader)s",
                &target_url,
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        let Ok(mut child) = cmd.spawn() else {
            return;
        };
        let stdout = child.stdout.take();
        let mut list: Vec<PlaylistItem> = Vec::new();
        let mut started_first = false;

        if let Some(out) = stdout {
            use tokio::io::{AsyncBufReadExt, BufReader};
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let parts: Vec<&str> = line.trim().split('\t').collect();
                if parts.len() < 2 {
                    continue;
                }
                let (pl_title, id, raw_t, dur, raw_a) = if parts.len() >= 4 {
                    (
                        parts[0].trim(),
                        parts[1].trim(),
                        parts[2].trim(),
                        parts[3].trim().parse::<i32>().unwrap_or(0),
                        parts.get(4).map(|s| s.trim()).unwrap_or(""),
                    )
                } else {
                    (
                        "",
                        parts[0].trim(),
                        parts[1].trim(),
                        parts.get(2).and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(0),
                        "",
                    )
                };
                if id.len() != 11 {
                    continue;
                }
                let title = clean_display_title(raw_t);
                let author = if !raw_a.is_empty() && raw_a != "NA" && raw_a != "None" {
                    clean_author(raw_a)
                } else {
                    String::new()
                };
                if !pl_title.is_empty() && pl_title != "NA" && pl_title != "None" {
                    STATE.lock().current_playlist_title = pl_title.to_owned();
                }
                let item = PlaylistItem {
                    id: id.to_owned(),
                    title: title.clone(),
                    author: author.clone(),
                    duration_seconds: dur,
                };
                list.push(item.clone());

                if play_first_if_no_video && !started_first {
                    let is_target = current_video_id
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .map(|cv| cv.eq_ignore_ascii_case(id))
                        .unwrap_or_else(|| list.len() == 1);
                    if is_target {
                        started_first = true;
                        let idx = (list.len() as i32) - 1;
                        {
                            let mut st = STATE.lock();
                            st.session_playlist = list.clone();
                            st.playlist = list.clone();
                            st.current_playlist_id = list_id.clone();
                            st.current_index = idx;
                            st.current_title = title.clone();
                        }
                        raise_title(&title);
                        raise_playlist_loaded(&list);
                        raise_playlist_index(idx);
                        load_and_play(format!("https://www.youtube.com/watch?v={id}"), false);
                    }
                } else if !play_first_if_no_video && (list.len() == 1 || list.len() % 5 == 0) {
                    {
                        let mut st = STATE.lock();
                        st.session_playlist = list.clone();
                        st.playlist = list.clone();
                        st.current_playlist_id = list_id.clone();
                        if !started_first {
                            st.current_index = -1;
                        }
                    }
                    raise_playlist_loaded(&list);
                    if !started_first {
                        started_first = true;
                        raise_playlist_index(-1);
                        schedule_preload_ahead();
                    }
                }
            }
        }
        let _ = tokio::time::timeout(Duration::from_secs(90), child.wait()).await;

        if !list.is_empty() {
            let found_idx = current_video_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .and_then(|cv| list.iter().position(|x| x.id.eq_ignore_ascii_case(cv)))
                .map(|i| i as i32)
                .unwrap_or_else(|| if play_first_if_no_video { 0 } else { -1 });
            {
                let mut st = STATE.lock();
                st.session_playlist = list.clone();
                st.playlist = list.clone();
                st.current_playlist_id = list_id;
                st.current_index = found_idx;
            }
            raise_playlist_loaded(&list);
            raise_playlist_index(found_idx);
            if !started_first && play_first_if_no_video {
                play_track_at_index(found_idx.max(0), false);
            }
            schedule_preload_ahead();
        }
    });
}

pub fn load_playlist_queue_only(playlist_url: String) {
    if extract_list_id(&playlist_url).is_none() {
        return;
    }
    let cur_vid = STATE.lock().current_video_id.clone();
    load_playlist_async(playlist_url, Some(cur_vid), false);
}

pub fn load_single_track_queue_only(video_id: String) {
    if video_id.trim().is_empty() {
        return;
    }
    RUNTIME.spawn(async move {
        let mut title = "Đang tải tên bài hát...".to_owned();
        let mut author = String::new();
        if let Some((t, a)) = fetch_oembed_meta(&video_id).await {
            if !t.is_empty() {
                title = t;
            }
            if !a.is_empty() {
                author = a;
            }
        }
        let item = PlaylistItem {
            id: video_id,
            title,
            author,
            duration_seconds: 0,
        };
        let list = vec![item];
        {
            let mut st = STATE.lock();
            st.session_playlist = list.clone();
            st.playlist = list.clone();
            st.current_playlist_id.clear();
            st.current_playlist_title.clear();
            st.current_index = -1;
        }
        raise_playlist_loaded(&list);
        raise_playlist_index(-1);
        schedule_preload_ahead();
    });
}

pub fn enqueue_track_list(
    video_ids: Vec<String>,
    current_video_id: Option<String>,
    current_title: Option<String>,
    current_author: Option<String>,
    current_dur: i32,
    playlist_title: Option<String>,
) {
    if video_ids.is_empty() {
        return;
    }
    let hist = storage::history_get();
    let saved = storage::saved_get();
    let mut list: Vec<PlaylistItem> = Vec::new();
    let mut start_idx: i32 = 0;

    for raw in video_ids {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (vid, mut dur) = if let Some((a, b)) = trimmed.split_once(':') {
            (a.trim().to_owned(), b.trim().parse::<i32>().unwrap_or(0))
        } else {
            (trimmed.to_owned(), 0)
        };
        if vid.is_empty() {
            continue;
        }
        let is_cur = current_video_id
            .as_deref()
            .map(|cv| cv.eq_ignore_ascii_case(&vid))
            .unwrap_or(false);
        if is_cur {
            start_idx = list.len() as i32;
            if current_dur > 0 {
                dur = current_dur;
            }
        }

        let mut title = if is_cur {
            current_title
                .as_deref()
                .map(clean_display_title)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Đang nạp bài hát...".into())
        } else {
            "Đang nạp bài hát...".into()
        };
        let mut author = if is_cur {
            current_author.as_deref().map(clean_author).unwrap_or_default()
        } else {
            String::new()
        };

        if title == "Đang nạp bài hát..." {
            if let Some(m) = hist.iter().chain(saved.iter()).find(|x| x.id.eq_ignore_ascii_case(&vid)) {
                if !is_placeholder_title(&m.title) {
                    title = m.title.clone();
                }
                if author.is_empty() && !m.author.trim().is_empty() {
                    author = m.author.clone();
                }
                if dur <= 0 && m.duration_seconds > 0 {
                    dur = m.duration_seconds;
                }
            }
        }

        list.push(PlaylistItem {
            id: vid,
            title,
            author,
            duration_seconds: dur,
        });
    }

    if list.is_empty() {
        return;
    }

    {
        let mut st = STATE.lock();
        st.session_playlist = list.clone();
        st.playlist = list.clone();
        st.current_index = start_idx;
        st.current_playlist_id.clear();
        st.current_playlist_title = playlist_title
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Danh sách kết hợp YouTube".into());
    }
    raise_playlist_loaded(&list);
    raise_playlist_index(start_idx);
    play_track_at_index(start_idx, false);
    resolve_missing_track_durations_async(None, None);

    RUNTIME.spawn(async move {
        let mut any_updated = false;
        let ids_to_resolve: Vec<String> = list
            .iter()
            .filter(|it| is_placeholder_title(&it.title) || it.author.trim().is_empty())
            .map(|it| it.id.clone())
            .collect();
        for vid in ids_to_resolve {
            if let Some((t, a)) = fetch_oembed_meta(&vid).await {
                let mut st = STATE.lock();
                if let Some(it) = st.session_playlist.iter_mut().find(|x| x.id.eq_ignore_ascii_case(&vid)) {
                    if !t.is_empty() {
                        it.title = t.clone();
                        any_updated = true;
                    }
                    if !a.is_empty() {
                        it.author = a.clone();
                        any_updated = true;
                    }
                }
                st.playlist = st.session_playlist.clone();
                let is_cur = st.current_video_id.eq_ignore_ascii_case(&vid);
                drop(st);
                if is_cur {
                    if !t.is_empty() {
                        raise_title(&t);
                    }
                    if !a.is_empty() {
                        raise_author(&a);
                    }
                }
                storage::history_update_track(
                    &vid,
                    if t.is_empty() { None } else { Some(&t) },
                    if a.is_empty() { None } else { Some(&a) },
                    None,
                );
            }
        }
        if any_updated {
            let pl = get_session_playlist();
            raise_playlist_loaded(&pl);
        }
    });
}

pub fn resolve_missing_track_durations_async(list_id: Option<String>, playlist_url: Option<String>) {
    let resolved_list_id = list_id
        .filter(|s| !s.trim().is_empty())
        .or_else(|| playlist_url.as_deref().and_then(extract_list_id));

    RUNTIME.spawn(async move {
        let mut any_updated = false;

        if let Some(ref lid) = resolved_list_id {
            let first_vid = {
                let st = STATE.lock();
                if !st.current_video_id.is_empty() {
                    st.current_video_id.clone()
                } else {
                    st.session_playlist.first().map(|x| x.id.clone()).unwrap_or_default()
                }
            };
            let mut payload = serde_json::json!({
                "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": "1.20230515.01.00", "hl": "vi", "gl": "VN" } },
                "playlistId": lid
            });
            if !first_vid.is_empty() {
                payload["videoId"] = Value::String(first_vid);
            }
            if let Ok(resp) = HTTP_CLIENT
                .post("https://music.youtube.com/youtubei/v1/next")
                .header("Origin", "https://music.youtube.com")
                .json(&payload)
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(root) = resp.json::<Value>().await {
                        let json_str = root.to_string();
                        for block in json_str.split("\"playlistPanelVideoRenderer\":{").skip(1) {
                            if let Some(vid_re) = Regex::new(r#""videoId"\s*:\s*"([a-zA-Z0-9_-]{11})""#).ok().and_then(|r| r.captures(block)) {
                                let vid = vid_re[1].to_owned();
                                let dur = Regex::new(r#""lengthText"\s*:\s*\{\s*"runs"\s*:\s*\[\s*\{\s*"text"\s*:\s*"([^"]+)""#)
                                    .ok()
                                    .and_then(|r| r.captures(block))
                                    .map(|c| crate::youtube::parse_duration_str(&c[1]))
                                    .unwrap_or(0);
                                if dur > 0 {
                                    let mut st = STATE.lock();
                                    if let Some(it) = st.session_playlist.iter_mut().find(|x| x.id.eq_ignore_ascii_case(&vid)) {
                                        if it.duration_seconds <= 0 {
                                            it.duration_seconds = dur;
                                            any_updated = true;
                                        }
                                    }
                                    st.playlist = st.session_playlist.clone();
                                    drop(st);
                                    storage::history_update_track(&vid, None, None, Some(dur));
                                    storage::saved_update_track(&vid, None, None, Some(dur));
                                }
                            }
                        }
                    }
                }
            }
        }

        if any_updated {
            raise_playlist_loaded(&get_session_playlist());
        }

        let remaining: Vec<String> = STATE
            .lock()
            .session_playlist
            .iter()
            .filter(|x| x.duration_seconds <= 0 && !x.id.trim().is_empty())
            .take(30)
            .map(|x| format!("https://www.youtube.com/watch?v={}", x.id))
            .collect();
        if remaining.is_empty() {
            return;
        }
        let Some(ytdlp) = storage::find_yt_dlp() else {
            return;
        };
        let mut cmd = tokio::process::Command::new(ytdlp);
        #[cfg(windows)]
        {
            cmd.creation_flags(0x08000000);
        }
        cmd.env("PYTHONIOENCODING", "utf-8")
            .args([
                "--encoding",
                "utf-8",
                "--flat-playlist",
                "--print",
                "%(id)s\t%(duration)s\t%(title)s\t%(uploader)s",
            ])
            .args(&remaining)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());

        if let Ok(mut child) = cmd.spawn() {
            if let Some(out) = child.stdout.take() {
                use tokio::io::{AsyncBufReadExt, BufReader};
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let parts: Vec<&str> = line.trim().split('\t').collect();
                    if parts.len() >= 2 {
                        let id = parts[0].trim();
                        let dur = parts[1].trim().parse::<i32>().unwrap_or(0);
                        let t = parts.get(2).map(|s| s.trim()).unwrap_or("");
                        let a = parts.get(3).map(|s| s.trim()).unwrap_or("");
                        {
                            let mut st = STATE.lock();
                            if let Some(it) = st.session_playlist.iter_mut().find(|x| x.id.eq_ignore_ascii_case(id)) {
                                if it.duration_seconds <= 0 && dur > 0 {
                                    it.duration_seconds = dur;
                                    any_updated = true;
                                }
                                if !t.is_empty() && is_placeholder_title(&it.title) {
                                    it.title = clean_display_title(t);
                                    any_updated = true;
                                }
                                if it.author.trim().is_empty() && !a.is_empty() && a != "NA" && a != "None" {
                                    it.author = clean_author(a);
                                    any_updated = true;
                                }
                            }
                            st.playlist = st.session_playlist.clone();
                        }
                        if dur > 0 {
                            storage::history_update_track(id, None, None, Some(dur));
                            storage::saved_update_track(id, None, None, Some(dur));
                        }
                    }
                }
            }
            let _ = tokio::time::timeout(Duration::from_secs(15), child.wait()).await;
        }

        if any_updated {
            raise_playlist_loaded(&get_session_playlist());
        }
    });
}

