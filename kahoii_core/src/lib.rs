pub mod audio_engine;
pub mod dsp;
pub mod firebase;
pub mod lyrics;
pub mod models;
pub mod paths;
pub mod player;
pub mod smtc;
pub mod storage;
pub mod youtube;
pub mod ytm_sync;

use models::{AppSettings, ArtistItem, CloudMusicPayload, LoopMode, PlaylistItem, UserPlaylist};
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};
use tokio::runtime::Runtime;

pub static RUNTIME: Lazy<Runtime> = Lazy::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .thread_name("kahoii-core-rt")
        .build()
        .expect("Failed to create Tokio runtime")
});

pub type EventCallback = extern "C" fn(event_name: *const c_char, payload_json: *const c_char, user_data: *mut c_void);

#[derive(Clone, Copy)]
struct CallbackRegistration {
    cb: EventCallback,
    user_data: usize,
}

static EVENT_CB: Lazy<RwLock<Option<CallbackRegistration>>> = Lazy::new(|| RwLock::new(None));

pub fn emit_event(event_name: &str, payload_json: &str) {
    if matches!(
        event_name,
        "history_changed" | "favorites_changed" | "playlists_changed" | "saved_tracks_changed"
    ) {
        firebase::request_auto_upload();
    }
    if matches!(event_name, "audio_state_changed" | "audio_playback_looped" | "audio_playback_ended") {
        player::sync_smtc_playback_state();
    }
    let reg = *EVENT_CB.read();
    if let Some(r) = reg {
        if let (Ok(c_ev), Ok(c_payload)) = (CString::new(event_name), CString::new(payload_json)) {
            (r.cb)(c_ev.as_ptr(), c_payload.as_ptr(), r.user_data as *mut c_void);
        }
    }
}

pub unsafe fn ptr_to_str<'a>(ptr: *const c_char) -> Option<&'a str> {
    if ptr.is_null() {
        return None;
    }
    CStr::from_ptr(ptr).to_str().ok()
}

pub fn into_raw_c_string(s: impl Into<String>) -> *mut c_char {
    let clean = s.into().replace('\0', "");
    match CString::new(clean) {
        Ok(cs) => cs.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn to_json_c<T: serde::Serialize>(val: &T) -> *mut c_char {
    match serde_json::to_string(val) {
        Ok(s) => into_raw_c_string(s),
        Err(_) => into_raw_c_string("null"),
    }
}

fn parse_str_vec(ptr: *const c_char) -> Vec<String> {
    unsafe { ptr_to_str(ptr) }
        .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .unwrap_or_default()
}

#[no_mangle]
pub extern "C" fn kahoii_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            let _ = CString::from_raw(ptr);
        }
    }
}

#[no_mangle]
pub extern "C" fn kahoii_core_version() -> *mut c_char {
    into_raw_c_string(env!("CARGO_PKG_VERSION"))
}

#[no_mangle]
pub extern "C" fn kahoii_set_event_callback(cb: Option<EventCallback>, user_data: *mut c_void) {
    let mut guard = EVENT_CB.write();
    *guard = cb.map(|f| CallbackRegistration {
        cb: f,
        user_data: user_data as usize,
    });
}

#[no_mangle]
pub extern "C" fn kahoii_init(base_dir: *const c_char, is_dev_hint: i32, _is_logged_in: i32) {
    let dir = unsafe { ptr_to_str(base_dir) };
    let dev = match is_dev_hint {
        1 => Some(true),
        0 => Some(false),
        _ => None,
    };
    paths::init_environment(dir, dev);
    dsp::init_from_disk();
    smtc::ensure_started();
    ytm_sync::init_and_start();
    player::warmup_stream_resolver();
    let user = firebase::init_session_from_disk();
    let logged = user.as_ref().map(|u| !u.id_token.trim().is_empty()).unwrap_or(false);
    storage::ensure_loaded(logged);
    lyrics::clean_corrupted_test_cache();
}

#[no_mangle]
pub extern "C" fn kahoii_paths_json() -> *mut c_char {
    to_json_c(&paths::get_paths_info())
}

// ---------- Settings ----------

#[no_mangle]
pub extern "C" fn kahoii_settings_get_json() -> *mut c_char {
    to_json_c(&storage::get_settings())
}

#[no_mangle]
pub extern "C" fn kahoii_settings_set_json(json: *const c_char, notify: i32) {
    if let Some(s) = unsafe { ptr_to_str(json) } {
        if let Ok(parsed) = serde_json::from_str::<AppSettings>(s) {
            storage::update_settings(parsed, notify != 0);
        }
    }
}

// ---------- History ----------

#[no_mangle]
pub extern "C" fn kahoii_history_set_logged_in(logged_in: i32) {
    storage::set_auth_logged_in(logged_in != 0);
}

#[no_mangle]
pub extern "C" fn kahoii_history_get_json() -> *mut c_char {
    to_json_c(&storage::history_get())
}

#[no_mangle]
pub extern "C" fn kahoii_history_get_deleted_ids_json() -> *mut c_char {
    to_json_c(&storage::history_get_deleted_ids())
}

#[no_mangle]
pub extern "C" fn kahoii_history_add_json(item_json: *const c_char) {
    if let Some(s) = unsafe { ptr_to_str(item_json) } {
        if let Ok(item) = serde_json::from_str::<PlaylistItem>(s) {
            storage::history_add_track(item);
        }
    }
}

#[no_mangle]
pub extern "C" fn kahoii_history_update(id: *const c_char, title: *const c_char, author: *const c_char, duration: i32) {
    if let Some(vid) = unsafe { ptr_to_str(id) } {
        let t = unsafe { ptr_to_str(title) };
        let a = unsafe { ptr_to_str(author) };
        let d = if duration > 0 { Some(duration) } else { None };
        storage::history_update_track(vid, t, a, d);
    }
}

#[no_mangle]
pub extern "C" fn kahoii_history_remove(id: *const c_char, protected_ids_json: *const c_char) {
    if let Some(vid) = unsafe { ptr_to_str(id) } {
        let protected = parse_str_vec(protected_ids_json);
        storage::history_remove_track(vid, &protected);
    }
}

#[no_mangle]
pub extern "C" fn kahoii_history_clear(except_video_id: *const c_char) {
    let ex = unsafe { ptr_to_str(except_video_id) };
    storage::history_clear(ex);
}

#[no_mangle]
pub extern "C" fn kahoii_history_merge(cloud_history_json: *const c_char, cloud_deleted_json: *const c_char) {
    let items: Vec<PlaylistItem> = unsafe { ptr_to_str(cloud_history_json) }
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let del = parse_str_vec(cloud_deleted_json);
    storage::history_merge(&items, &del);
}

#[no_mangle]
pub extern "C" fn kahoii_clean_temp_files(force_clean_all: i32, protected_audio_ids_json: *const c_char) {
    let protected = parse_str_vec(protected_audio_ids_json);
    storage::clean_non_history_temp_files(force_clean_all != 0, &protected);
}

#[no_mangle]
pub extern "C" fn kahoii_delete_cached_audio(id: *const c_char, protected_ids_json: *const c_char) {
    if let Some(vid) = unsafe { ptr_to_str(id) } {
        let protected = parse_str_vec(protected_ids_json);
        storage::delete_cached_audio_for_track(vid, &protected);
    }
}

// ---------- Favorites ----------

#[no_mangle]
pub extern "C" fn kahoii_favorites_get_json() -> *mut c_char {
    to_json_c(&storage::favorites_get())
}

#[no_mangle]
pub extern "C" fn kahoii_favorites_is_favorite(id: *const c_char) -> i32 {
    unsafe { ptr_to_str(id) }
        .map(|vid| if storage::favorites_is_favorite(vid) { 1 } else { 0 })
        .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn kahoii_favorites_toggle_json(item_json: *const c_char) -> i32 {
    if let Some(s) = unsafe { ptr_to_str(item_json) } {
        if let Ok(item) = serde_json::from_str::<PlaylistItem>(s) {
            return if storage::favorites_toggle(item) { 1 } else { 0 };
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn kahoii_favorites_add_json(item_json: *const c_char) {
    if let Some(s) = unsafe { ptr_to_str(item_json) } {
        if let Ok(item) = serde_json::from_str::<PlaylistItem>(s) {
            storage::favorites_add(item);
        }
    }
}

#[no_mangle]
pub extern "C" fn kahoii_favorites_remove(id: *const c_char) {
    if let Some(vid) = unsafe { ptr_to_str(id) } {
        storage::favorites_remove(vid);
    }
}

#[no_mangle]
pub extern "C" fn kahoii_favorites_clear() {
    storage::favorites_clear();
}

#[no_mangle]
pub extern "C" fn kahoii_favorites_merge_json(cloud_json: *const c_char) {
    let items: Vec<PlaylistItem> = unsafe { ptr_to_str(cloud_json) }
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    storage::favorites_merge(&items);
}

#[no_mangle]
pub extern "C" fn kahoii_favorites_reload() {
    storage::favorites_reload();
}

// ---------- Playlists ----------

#[no_mangle]
pub extern "C" fn kahoii_playlists_get_json() -> *mut c_char {
    to_json_c(&storage::playlists_get())
}

#[no_mangle]
pub extern "C" fn kahoii_playlists_save_json(name: *const c_char, items_json: *const c_char) -> *mut c_char {
    let pl_name = unsafe { ptr_to_str(name) }.unwrap_or("");
    let items: Vec<PlaylistItem> = unsafe { ptr_to_str(items_json) }
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    to_json_c(&storage::playlists_save(pl_name, items))
}

#[no_mangle]
pub extern "C" fn kahoii_playlists_clear_all() {
    storage::playlists_clear_all();
}

#[no_mangle]
pub extern "C" fn kahoii_playlists_delete(id: *const c_char) -> i32 {
    unsafe { ptr_to_str(id) }
        .map(|s| if storage::playlists_delete(s) { 1 } else { 0 })
        .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn kahoii_playlists_rename(id: *const c_char, new_name: *const c_char) -> i32 {
    match (unsafe { ptr_to_str(id) }, unsafe { ptr_to_str(new_name) }) {
        (Some(i), Some(n)) => if storage::playlists_rename(i, n) { 1 } else { 0 },
        _ => 0,
    }
}

#[no_mangle]
pub extern "C" fn kahoii_playlists_add_track_json(playlist_id: *const c_char, item_json: *const c_char) -> i32 {
    match (unsafe { ptr_to_str(playlist_id) }, unsafe { ptr_to_str(item_json) }) {
        (Some(pid), Some(js)) => {
            if let Ok(item) = serde_json::from_str::<PlaylistItem>(js) {
                return if storage::playlists_add_track(pid, item) { 1 } else { 0 };
            }
            0
        }
        _ => 0,
    }
}

#[no_mangle]
pub extern "C" fn kahoii_playlists_remove_track(playlist_id: *const c_char, video_id: *const c_char) -> i32 {
    match (unsafe { ptr_to_str(playlist_id) }, unsafe { ptr_to_str(video_id) }) {
        (Some(pid), Some(vid)) => if storage::playlists_remove_track(pid, vid) { 1 } else { 0 },
        _ => 0,
    }
}

#[no_mangle]
pub extern "C" fn kahoii_playlists_add_or_merge_json(col_json: *const c_char) {
    if let Some(s) = unsafe { ptr_to_str(col_json) } {
        if let Ok(col) = serde_json::from_str::<UserPlaylist>(s) {
            storage::playlists_add_or_merge(col);
        }
    }
}

// ---------- Saved Tracks ----------

#[no_mangle]
pub extern "C" fn kahoii_saved_get_json() -> *mut c_char {
    to_json_c(&storage::saved_get())
}

#[no_mangle]
pub extern "C" fn kahoii_saved_is_saving() -> i32 {
    if storage::saved_is_saving() { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn kahoii_saved_is_in_list(id: *const c_char) -> i32 {
    unsafe { ptr_to_str(id) }
        .map(|vid| if storage::saved_is_in_list(vid) { 1 } else { 0 })
        .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn kahoii_saved_is_saved(id: *const c_char) -> i32 {
    unsafe { ptr_to_str(id) }
        .map(|vid| if storage::saved_is_track_saved(vid) { 1 } else { 0 })
        .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn kahoii_saved_find_audio(id: *const c_char) -> *mut c_char {
    unsafe { ptr_to_str(id) }
        .and_then(storage::find_saved_audio_file)
        .map(|p| into_raw_c_string(p.to_string_lossy().into_owned()))
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "C" fn kahoii_saved_find_thumb(id: *const c_char) -> *mut c_char {
    unsafe { ptr_to_str(id) }
        .and_then(storage::find_saved_thumb_file)
        .map(|p| into_raw_c_string(p.to_string_lossy().into_owned()))
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "C" fn kahoii_saved_update_track(id: *const c_char, title: *const c_char, author: *const c_char, duration: i32) {
    if let Some(vid) = unsafe { ptr_to_str(id) } {
        let t = unsafe { ptr_to_str(title) };
        let a = unsafe { ptr_to_str(author) };
        let d = if duration > 0 { Some(duration) } else { None };
        storage::saved_update_track(vid, t, a, d);
    }
}

#[no_mangle]
pub extern "C" fn kahoii_saved_merge_json(cloud_json: *const c_char) {
    let items: Vec<PlaylistItem> = unsafe { ptr_to_str(cloud_json) }
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    storage::saved_merge(&items);
}

#[no_mangle]
pub extern "C" fn kahoii_saved_delete(id: *const c_char) -> i32 {
    unsafe { ptr_to_str(id) }
        .map(|vid| if storage::saved_delete(vid) { 1 } else { 0 })
        .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn kahoii_saved_clear_all(except_id: *const c_char) {
    let ex = unsafe { ptr_to_str(except_id) };
    storage::saved_clear_all(ex);
}

#[no_mangle]
pub extern "C" fn kahoii_saved_save_async(item_json: *const c_char, request_id: *const c_char) {
    if let (Some(js), Some(rid)) = (unsafe { ptr_to_str(item_json) }, unsafe { ptr_to_str(request_id) }) {
        if let Ok(item) = serde_json::from_str::<PlaylistItem>(js) {
            storage::saved_save_track_async(item, rid.to_owned());
        }
    }
}

#[no_mangle]
pub extern "C" fn kahoii_saved_cancel_downloads() {
    storage::saved_cancel_downloads();
}

// ---------- Firebase Auth & Sync ----------

#[no_mangle]
pub extern "C" fn kahoii_auth_current_user_json() -> *mut c_char {
    to_json_c(&firebase::current_user())
}

#[no_mangle]
pub extern "C" fn kahoii_auth_is_logged_in() -> i32 {
    if firebase::is_logged_in() { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn kahoii_auth_get_avatar_base64() -> *mut c_char {
    match firebase::get_avatar_base64() {
        Some(b) => into_raw_c_string(b),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn kahoii_auth_sign_up_json(email: *const c_char, password: *const c_char, remember_me: i32) -> *mut c_char {
    let em = unsafe { ptr_to_str(email) }.unwrap_or("");
    let pw = unsafe { ptr_to_str(password) }.unwrap_or("");
    let res = RUNTIME.block_on(firebase::sign_up(em, pw, remember_me != 0));
    to_json_c(&res)
}

#[no_mangle]
pub extern "C" fn kahoii_auth_sign_in_json(email: *const c_char, password: *const c_char, remember_me: i32) -> *mut c_char {
    let em = unsafe { ptr_to_str(email) }.unwrap_or("");
    let pw = unsafe { ptr_to_str(password) }.unwrap_or("");
    let res = RUNTIME.block_on(firebase::sign_in(em, pw, remember_me != 0));
    to_json_c(&res)
}

#[no_mangle]
pub extern "C" fn kahoii_auth_reset_password_json(email: *const c_char) -> *mut c_char {
    let em = unsafe { ptr_to_str(email) }.unwrap_or("");
    let res = RUNTIME.block_on(firebase::send_password_reset_email(em));
    to_json_c(&res)
}

#[no_mangle]
pub extern "C" fn kahoii_auth_sign_in_refresh_token_json(refresh_token: *const c_char, email_hint: *const c_char) -> *mut c_char {
    let rt = unsafe { ptr_to_str(refresh_token) }.unwrap_or("");
    let eh = unsafe { ptr_to_str(email_hint) };
    let res = RUNTIME.block_on(firebase::sign_in_with_refresh_token(rt, eh));
    to_json_c(&res)
}

#[no_mangle]
pub extern "C" fn kahoii_auth_get_valid_token() -> *mut c_char {
    match RUNTIME.block_on(firebase::get_valid_token()) {
        Some(t) => into_raw_c_string(t),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn kahoii_auth_refresh_token() -> i32 {
    if RUNTIME.block_on(firebase::refresh_token()) { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn kahoii_auth_save_avatar_base64(b64: *const c_char) -> i32 {
    let s = unsafe { ptr_to_str(b64) }.unwrap_or("");
    if RUNTIME.block_on(firebase::save_and_upload_avatar_base64(s)) { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn kahoii_auth_sign_out(except_video_id: *const c_char) {
    let ex = unsafe { ptr_to_str(except_video_id) };
    firebase::sign_out(ex);
}

#[no_mangle]
pub extern "C" fn kahoii_sync_init_auto() {
    firebase::initialize_auto_sync();
}

#[no_mangle]
pub extern "C" fn kahoii_sync_get_status_json() -> *mut c_char {
    to_json_c(&firebase::get_sync_status())
}

#[no_mangle]
pub extern "C" fn kahoii_sync_trigger_manual() {
    RUNTIME.block_on(firebase::trigger_manual_sync());
}

#[no_mangle]
pub extern "C" fn kahoii_sync_trigger_auto_fetch() {
    RUNTIME.block_on(firebase::trigger_auto_fetch());
}

#[no_mangle]
pub extern "C" fn kahoii_sync_request_upload() {
    firebase::request_auto_upload();
}

#[no_mangle]
pub extern "C" fn kahoii_sync_flush_on_exit() {
    firebase::flush_sync_on_exit();
}

#[no_mangle]
pub extern "C" fn kahoii_sync_upload_json(payload_json: *const c_char) -> i32 {
    if let Some(s) = unsafe { ptr_to_str(payload_json) } {
        if let Ok(p) = serde_json::from_str::<CloudMusicPayload>(s) {
            return if RUNTIME.block_on(firebase::sync_upload(p)) { 1 } else { 0 };
        }
    }
    0
}

// ---------- YouTube Search & Discovery ----------

#[no_mangle]
pub extern "C" fn kahoii_yt_search_batch_json(query: *const c_char, continuation_token: *const c_char) -> *mut c_char {
    let q = unsafe { ptr_to_str(query) }.unwrap_or("");
    let tok = unsafe { ptr_to_str(continuation_token) }.filter(|s| !s.trim().is_empty());
    let res = RUNTIME.block_on(youtube::search_batch(q, tok));
    to_json_c(&res)
}

#[no_mangle]
pub extern "C" fn kahoii_yt_search_structured_json(query: *const c_char) -> *mut c_char {
    let q = unsafe { ptr_to_str(query) }.unwrap_or("");
    let res = RUNTIME.block_on(youtube::search_structured(q));
    to_json_c(&res)
}

#[no_mangle]
pub extern "C" fn kahoii_yt_discovery_feed_json() -> *mut c_char {
    let res = RUNTIME.block_on(ytm_sync::fetch_personalized_discovery());
    to_json_c(&res)
}

#[no_mangle]
pub extern "C" fn kahoii_yt_radio_json(video_id: *const c_char) -> *mut c_char {
    let vid = unsafe { ptr_to_str(video_id) }.unwrap_or("");
    let res = RUNTIME.block_on(ytm_sync::fetch_ytm_radio(vid));
    to_json_c(&res)
}

#[no_mangle]
pub extern "C" fn kahoii_yt_artist_profile_json(artist_json: *const c_char) -> *mut c_char {
    let artist: ArtistItem = unsafe { ptr_to_str(artist_json) }
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let res = RUNTIME.block_on(youtube::get_artist_profile(artist));
    to_json_c(&res)
}

#[no_mangle]
pub extern "C" fn kahoii_yt_get_cached_artist(video_id: *const c_char) -> *mut c_char {
    unsafe { ptr_to_str(video_id) }
        .and_then(youtube::get_cached_artist)
        .map(into_raw_c_string)
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "C" fn kahoii_yt_queue_resolve_artist(video_id: *const c_char) {
    if let Some(vid) = unsafe { ptr_to_str(video_id) } {
        youtube::queue_resolve_artist(vid.to_owned());
    }
}

// ---------- Lyrics & Romanization ----------

#[no_mangle]
pub extern "C" fn kahoii_lyrics_fetch_json(
    video_id: *const c_char,
    title: *const c_char,
    artist: *const c_char,
    duration_seconds: i32,
    force_refresh: i32,
) -> *mut c_char {
    let vid = unsafe { ptr_to_str(video_id) }.unwrap_or("");
    let t = unsafe { ptr_to_str(title) }.unwrap_or("");
    let a = unsafe { ptr_to_str(artist) }.unwrap_or("");
    let res = RUNTIME.block_on(lyrics::fetch_lyrics(vid, t, a, duration_seconds, force_refresh != 0));
    to_json_c(&res)
}

#[no_mangle]
pub extern "C" fn kahoii_lyrics_prefetch(
    video_id: *const c_char,
    title: *const c_char,
    artist: *const c_char,
    duration_seconds: i32,
) {
    let vid = unsafe { ptr_to_str(video_id) }.unwrap_or("").to_owned();
    let t = unsafe { ptr_to_str(title) }.unwrap_or("").to_owned();
    let a = unsafe { ptr_to_str(artist) }.unwrap_or("").to_owned();
    lyrics::prefetch_lyrics(vid, t, a, duration_seconds);
}

#[no_mangle]
pub extern "C" fn kahoii_lyrics_purge_cache(video_id: *const c_char) {
    if let Some(vid) = unsafe { ptr_to_str(video_id) } {
        lyrics::purge_disk_cache(vid);
    }
}

// ---------- Audio Player & yt-dlp Engine ----------

#[no_mangle]
pub extern "C" fn kahoii_player_snapshot_json() -> *mut c_char {
    to_json_c(&player::get_snapshot())
}

#[no_mangle]
pub extern "C" fn kahoii_player_get_playlist_json() -> *mut c_char {
    to_json_c(&player::get_playlist())
}

#[no_mangle]
pub extern "C" fn kahoii_player_get_session_playlist_json() -> *mut c_char {
    to_json_c(&player::get_session_playlist())
}

#[no_mangle]
pub extern "C" fn kahoii_player_play() {
    player::play();
}

#[no_mangle]
pub extern "C" fn kahoii_player_pause() {
    player::pause();
}

#[no_mangle]
pub extern "C" fn kahoii_player_toggle_play_pause() {
    player::toggle_play_pause();
}

#[no_mangle]
pub extern "C" fn kahoii_player_stop_and_clear() {
    player::stop_and_clear();
}

#[no_mangle]
pub extern "C" fn kahoii_player_set_volume(vol: f32) {
    player::set_volume(vol);
}

#[no_mangle]
pub extern "C" fn kahoii_player_seek_ms(ms: i64) {
    player::seek_ms(ms);
}

#[no_mangle]
pub extern "C" fn kahoii_player_seek_normalized(progress: f32) {
    player::seek_normalized(progress);
}

#[no_mangle]
pub extern "C" fn kahoii_player_set_loop_mode(mode: i32) {
    let lm = match mode {
        1 => LoopMode::All,
        2 => LoopMode::One,
        3 => LoopMode::Shuffle,
        _ => LoopMode::Off,
    };
    player::set_loop_mode(lm);
}

#[no_mangle]
pub extern "C" fn kahoii_player_load_and_play(input: *const c_char, preserve_queue_source: i32) {
    if let Some(s) = unsafe { ptr_to_str(input) } {
        player::load_and_play(s.to_owned(), preserve_queue_source != 0);
    }
}

#[no_mangle]
pub extern "C" fn kahoii_player_play_track_at_index(index: i32, debounce: i32) {
    player::play_track_at_index(index, debounce != 0);
}

#[no_mangle]
pub extern "C" fn kahoii_player_play_next(debounce: i32) {
    player::play_next(debounce != 0);
}

#[no_mangle]
pub extern "C" fn kahoii_player_play_random_next(debounce: i32) {
    player::play_random_next(debounce != 0);
}

#[no_mangle]
pub extern "C" fn kahoii_player_play_previous(debounce: i32) {
    player::play_previous(debounce != 0);
}

#[no_mangle]
pub extern "C" fn kahoii_player_play_list_json(
    items_json: *const c_char,
    start_index: i32,
    source: i32,
    playlist_title: *const c_char,
    playlist_id: *const c_char,
    is_from_history: i32,
) {
    let items: Vec<PlaylistItem> = unsafe { ptr_to_str(items_json) }
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let src = match source {
        1 => player::ActiveQueueSource::History,
        2 => player::ActiveQueueSource::Saved,
        3 => player::ActiveQueueSource::Favorites,
        4 => player::ActiveQueueSource::Collection,
        _ => player::ActiveQueueSource::Playlist,
    };
    let pt = unsafe { ptr_to_str(playlist_title) }.map(|s| s.to_owned());
    let pid = unsafe { ptr_to_str(playlist_id) }.map(|s| s.to_owned());
    player::play_list(items, start_index, src, pt, pid, is_from_history != 0);
}

#[no_mangle]
pub extern "C" fn kahoii_player_set_playlist_json(
    items_json: *const c_char,
    initial_index: i32,
    playlist_title: *const c_char,
    playlist_id: *const c_char,
) {
    let items: Vec<PlaylistItem> = unsafe { ptr_to_str(items_json) }
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let pt = unsafe { ptr_to_str(playlist_title) }.map(|s| s.to_owned());
    let pid = unsafe { ptr_to_str(playlist_id) }.map(|s| s.to_owned());
    player::set_playlist(items, initial_index, pt, pid);
}

#[no_mangle]
pub extern "C" fn kahoii_player_add_to_playlist_json(item_json: *const c_char) {
    if let Some(s) = unsafe { ptr_to_str(item_json) } {
        if let Ok(item) = serde_json::from_str::<PlaylistItem>(s) {
            player::add_to_playlist(item);
        }
    }
}

#[no_mangle]
pub extern "C" fn kahoii_player_remove_from_playlist(index: i32) {
    player::remove_from_playlist(index);
}

#[no_mangle]
pub extern "C" fn kahoii_player_remove_track_by_id(track_id: *const c_char) {
    if let Some(tid) = unsafe { ptr_to_str(track_id) } {
        player::remove_track_by_id(tid);
    }
}

#[no_mangle]
pub extern "C" fn kahoii_player_clear_playlist() {
    player::clear_playlist();
}

#[no_mangle]
pub extern "C" fn kahoii_player_retain_only_current() {
    player::retain_only_current_track();
}

#[no_mangle]
pub extern "C" fn kahoii_player_restore_session_playlist(index: i32) {
    player::restore_session_playlist(index);
}

#[no_mangle]
pub extern "C" fn kahoii_player_enqueue_and_play(
    video_id: *const c_char,
    title: *const c_char,
    author: *const c_char,
    duration_seconds: i32,
    custom_url: *const c_char,
) {
    let vid = unsafe { ptr_to_str(video_id) }.unwrap_or("").to_owned();
    let t = unsafe { ptr_to_str(title) }.map(|s| s.to_owned());
    let a = unsafe { ptr_to_str(author) }.map(|s| s.to_owned());
    let cu = unsafe { ptr_to_str(custom_url) }.map(|s| s.to_owned());
    player::enqueue_and_play_track(vid, t, a, duration_seconds, cu);
}

#[no_mangle]
pub extern "C" fn kahoii_player_load_playlist_async(
    playlist_url: *const c_char,
    current_video_id: *const c_char,
    play_first_if_no_video: i32,
) {
    let url = unsafe { ptr_to_str(playlist_url) }.unwrap_or("").to_owned();
    let cv = unsafe { ptr_to_str(current_video_id) }.map(|s| s.to_owned());
    player::load_playlist_async(url, cv, play_first_if_no_video != 0);
}

#[no_mangle]
pub extern "C" fn kahoii_player_load_playlist_queue_only(playlist_url: *const c_char) {
    if let Some(url) = unsafe { ptr_to_str(playlist_url) } {
        player::load_playlist_queue_only(url.to_owned());
    }
}

#[no_mangle]
pub extern "C" fn kahoii_player_load_single_track_queue_only(video_id: *const c_char) {
    if let Some(vid) = unsafe { ptr_to_str(video_id) } {
        player::load_single_track_queue_only(vid.to_owned());
    }
}

#[no_mangle]
pub extern "C" fn kahoii_player_enqueue_track_list_json(
    video_ids_json: *const c_char,
    current_video_id: *const c_char,
    current_title: *const c_char,
    current_author: *const c_char,
    current_dur: i32,
    playlist_title: *const c_char,
) {
    let ids = parse_str_vec(video_ids_json);
    let cv = unsafe { ptr_to_str(current_video_id) }.map(|s| s.to_owned());
    let ct = unsafe { ptr_to_str(current_title) }.map(|s| s.to_owned());
    let ca = unsafe { ptr_to_str(current_author) }.map(|s| s.to_owned());
    let pt = unsafe { ptr_to_str(playlist_title) }.map(|s| s.to_owned());
    player::enqueue_track_list(ids, cv, ct, ca, current_dur, pt);
}

#[no_mangle]
pub extern "C" fn kahoii_player_resolve_missing_durations(
    list_id: *const c_char,
    playlist_url: *const c_char,
) {
    let lid = unsafe { ptr_to_str(list_id) }.map(|s| s.to_owned());
    let purl = unsafe { ptr_to_str(playlist_url) }.map(|s| s.to_owned());
    player::resolve_missing_track_durations_async(lid, purl);
}

#[no_mangle]
pub extern "C" fn kahoii_player_find_yt_dlp() -> *mut c_char {
    match storage::find_yt_dlp() {
        Some(p) => into_raw_c_string(p.to_string_lossy().into_owned()),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn kahoii_player_maintain_cache(current_file: *const c_char) {
    let cur = unsafe { ptr_to_str(current_file) };
    player::maintain_cache(cur);
}

#[no_mangle]
pub extern "C" fn kahoii_player_clean_unused_temp(current_file: *const c_char) {
    let cur = unsafe { ptr_to_str(current_file) };
    player::clean_unused_temp_audio(cur);
}

#[no_mangle]
pub extern "C" fn kahoii_player_notify_device_changed() {
    audio_engine::notify_device_changed();
}

#[no_mangle]
pub extern "C" fn kahoii_player_clean_display_title(title: *const c_char) -> *mut c_char {
    let t = unsafe { ptr_to_str(title) }.unwrap_or("");
    into_raw_c_string(player::clean_display_title(t))
}

#[no_mangle]
pub extern "C" fn kahoii_player_clean_author(author: *const c_char) -> *mut c_char {
    let a = unsafe { ptr_to_str(author) }.unwrap_or("");
    into_raw_c_string(player::clean_author(a))
}

#[no_mangle]
pub extern "C" fn kahoii_player_extract_video_id(url: *const c_char) -> *mut c_char {
    match unsafe { ptr_to_str(url) }.and_then(player::extract_video_id) {
        Some(v) => into_raw_c_string(v),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn kahoii_player_extract_list_id(url: *const c_char) -> *mut c_char {
    match unsafe { ptr_to_str(url) }.and_then(player::extract_list_id) {
        Some(v) => into_raw_c_string(v),
        None => std::ptr::null_mut(),
    }
}

// ---------- Audio DSP (Equalizer, Normalization, Crossfade, FFT Spectrum) ----------

#[no_mangle]
pub extern "C" fn kahoii_audio_get_effects_json() -> *mut c_char {
    to_json_c(&dsp::get_config())
}

#[no_mangle]
pub extern "C" fn kahoii_audio_set_effects_json(json: *const c_char, save: i32) {
    if let Some(s) = unsafe { ptr_to_str(json) } {
        if let Ok(cfg) = serde_json::from_str::<dsp::AudioEffectsConfig>(s) {
            dsp::set_config(cfg, save != 0);
        }
    }
}

#[no_mangle]
pub extern "C" fn kahoii_audio_get_presets_json() -> *mut c_char {
    to_json_c(&dsp::built_in_presets())
}

#[no_mangle]
pub extern "C" fn kahoii_audio_get_spectrum(out_ptr: *mut f32, max_len: i32) -> i32 {
    if out_ptr.is_null() || max_len <= 0 {
        return 0;
    }
    let snap = dsp::get_spectrum_snapshot();
    let count = (max_len as usize).min(snap.len());
    unsafe {
        std::ptr::copy_nonoverlapping(snap.as_ptr(), out_ptr, count);
    }
    count as i32
}

// ---------- YouTube Music Account Sync & Bridge ----------

#[no_mangle]
pub extern "C" fn kahoii_ytm_status_json() -> *mut c_char {
    to_json_c(&ytm_sync::get_status())
}

#[no_mangle]
pub extern "C" fn kahoii_ytm_connect_cookie_json(cookie: *const c_char, auth_user: *const c_char) -> *mut c_char {
    let ck = unsafe { ptr_to_str(cookie) }.unwrap_or("").to_owned();
    let au = unsafe { ptr_to_str(auth_user) }.unwrap_or("0").to_owned();
    match ytm_sync::connect_with_cookie_async(ck, au, String::new(), String::new()) {
        Ok(st) => to_json_c(&serde_json::json!({ "success": true, "status": st })),
        Err(err) => to_json_c(&serde_json::json!({ "success": false, "error": err })),
    }
}

#[no_mangle]
pub extern "C" fn kahoii_ytm_disconnect() {
    ytm_sync::disconnect();
}

#[no_mangle]
pub extern "C" fn kahoii_ytm_sync_now() {
    ytm_sync::sync_now_async();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_roundtrip() {
        let ptr = kahoii_core_version();
        assert!(!ptr.is_null());
        let s = unsafe { CStr::from_ptr(ptr).to_str().unwrap().to_owned() };
        assert_eq!(s, "0.1.0");
        kahoii_free_string(ptr);
    }

    #[test]
    fn paths_and_playlists_crud() {
        let tmp = std::env::temp_dir().join("kahoii_core_test_unit");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        paths::init_environment(Some(tmp.to_str().unwrap()), Some(false));
        storage::ensure_loaded(true);

        let pl = storage::playlists_save(
            "Test Rust PL",
            vec![PlaylistItem {
                id: "abc123def45".into(),
                title: "Test Song".into(),
                author: "Artist".into(),
                duration_seconds: 180,
            }],
        );
        assert_eq!(pl.name, "Test Rust PL");
        assert_eq!(pl.items.len(), 1);
        assert!(storage::playlists_rename(&pl.id, "Renamed PL"));
        let all = storage::playlists_get();
        assert!(all.iter().any(|p| p.name == "Renamed PL"));
        assert!(storage::playlists_delete(&pl.id));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn lyrics_and_youtube_helpers() {
        assert_eq!(youtube::parse_duration_str("3:42"), 222);
        assert_eq!(youtube::parse_duration_str("1:02:03"), 3723);
        let parsed = lyrics::parse_lrc("[00:12.34]Hello\n[01:05.5]World", "vid", "T", "A").unwrap();
        assert!(parsed.has_lyrics && parsed.is_synced);
        assert_eq!(parsed.lines.len(), 2);
        assert_eq!(parsed.lines[0].timestamp_ms, 12340);
        assert_eq!(parsed.lines[1].timestamp_ms, 65500);
        assert!(lyrics::contains_cjk("ロクデナシ"));
        assert!(!lyrics::contains_cjk("Rokudenashi"));
    }

    #[test]
    fn player_url_and_clean_helpers() {
        assert_eq!(
            player::extract_video_id("https://www.youtube.com/watch?v=CPMeAupO1zA&list=PL123"),
            Some("CPMeAupO1zA".to_owned())
        );
        assert_eq!(
            player::extract_video_id("https://youtu.be/fLjljXFyWxs"),
            Some("fLjljXFyWxs".to_owned())
        );
        assert_eq!(
            player::extract_list_id("https://www.youtube.com/watch?v=abc12345678&list=PLxyz_99"),
            Some("PLxyz_99".to_owned())
        );
        assert_eq!(player::clean_author("Nowlu - Topic"), "Nowlu");
        assert_eq!(player::clean_display_title("Ｐｌａｙ　Ｔｅｓｔ🎵"), "Play Test");
    }

    #[test]
    fn dsp_and_ytm_sync_helpers() {
        let presets = dsp::built_in_presets();
        assert!(presets.len() >= 6);
        let mut proc_dsp = dsp::DspProcessor::new(48000, 2);
        let mut buf = vec![0.3f32; 2048];
        proc_dsp.process_chunk(&mut buf, 1.0);
        assert!(buf.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
        let spec = dsp::get_spectrum_snapshot();
        assert_eq!(spec.len(), dsp::SPECTRUM_BANDS);

        let ck = ytm_sync::normalize_cookie_input("Host: music.youtube.com\r\nCookie: SAPISID=abc123; SID=xyz\r\nUser-Agent: test");
        assert_eq!(ck, "SAPISID=abc123; SID=xyz");
    }

    #[test]
    fn settings_get_and_update_no_deadlock() {
        let _ = storage::get_settings();
        let mut s = storage::get_settings();
        s.is_maximized_mode = true;
        storage::update_settings(s, false);
        assert!(storage::get_settings().is_maximized_mode);
    }
}
