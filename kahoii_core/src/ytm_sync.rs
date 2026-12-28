use crate::models::{ArtistItem, PlaylistItem, UserPlaylist};
use crate::youtube::{self, DiscoveryFeedResult};
use crate::{emit_event, paths, storage, RUNTIME};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const BRIDGE_PORT: u16 = 47291;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct YtmAuthData {
    #[serde(default)]
    pub cookie: String,
    #[serde(default = "default_zero_str")]
    pub auth_user: String,
    #[serde(default)]
    pub account_name: String,
    #[serde(default)]
    pub account_email: String,
    #[serde(default)]
    pub connected_epoch: i64,
}

fn default_zero_str() -> String {
    "0".to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct YtmStatus {
    pub is_connected: bool,
    pub is_syncing: bool,
    pub account_name: String,
    pub account_email: String,
    pub last_sync_iso: String,
    pub liked_count: usize,
    pub playlist_count: usize,
    pub message: String,
    pub bridge_port: u16,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BridgeConnectBody {
    #[serde(default)]
    cookie: String,
    #[serde(default)]
    auth_user: String,
    #[serde(default)]
    account_name: String,
    #[serde(default)]
    account_email: String,
}

static AUTH_DATA: Lazy<Mutex<Option<YtmAuthData>>> = Lazy::new(|| Mutex::new(load_auth_from_disk()));
static STATUS: Lazy<Mutex<YtmStatus>> = Lazy::new(|| Mutex::new(YtmStatus {
    bridge_port: BRIDGE_PORT,
    ..Default::default()
}));
static BRIDGE_STARTED: AtomicBool = AtomicBool::new(false);
static IS_SYNCING: AtomicBool = AtomicBool::new(false);
static SUPPRESS_MUTATIONS: AtomicBool = AtomicBool::new(false);

static HTTP_CLIENT: Lazy<reqwest::Client> = Lazy::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36")
        .build()
        .expect("ytm_sync reqwest client")
});

static DUR_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d+:\d+(?::\d+)?$").unwrap());

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn sha1_hex(input: &[u8]) -> String {
    let mut h0: u32 = 0x67452301;
    let mut h1: u32 = 0xEFCDAB89;
    let mut h2: u32 = 0x98BADCFE;
    let mut h3: u32 = 0x10325476;
    let mut h4: u32 = 0xC3D2E1F0;

    let bit_len = (input.len() as u64) * 8;
    let mut msg = input.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    format!("{h0:08x}{h1:08x}{h2:08x}{h3:08x}{h4:08x}")
}

fn load_auth_from_disk() -> Option<YtmAuthData> {
    let p = paths::ytm_auth_json_file();
    let text = fs::read_to_string(p).ok()?;
    let data = serde_json::from_str::<YtmAuthData>(&text).ok()?;
    if data.cookie.trim().is_empty() {
        None
    } else {
        Some(data)
    }
}

fn save_auth_to_disk(auth: Option<&YtmAuthData>) {
    paths::ensure_directories_exist();
    let p = paths::ytm_auth_json_file();
    match auth {
        Some(a) => {
            if let Ok(json) = serde_json::to_string_pretty(a) {
                let _ = fs::write(p, json);
            }
        }
        None => {
            let _ = fs::remove_file(p);
        }
    }
}

pub fn normalize_cookie_input(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    // Check if user pasted full HTTP request headers block containing "cookie: ..."
    if trimmed.contains('\n') {
        let mut netscape_pairs = Vec::new();
        for line in trimmed.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            if let Some(rest) = l.strip_prefix("Cookie:").or_else(|| l.strip_prefix("cookie:")) {
                return rest.trim().to_owned();
            }
            // Netscape cookies.txt tab-separated format
            let cols: Vec<&str> = l.split('\t').collect();
            if cols.len() >= 7 && (cols[0].contains("youtube.com") || cols[0].contains("google.com")) {
                netscape_pairs.push(format!("{}={}", cols[5].trim(), cols[6].trim()));
            }
        }
        if !netscape_pairs.is_empty() {
            return netscape_pairs.join("; ");
        }
    }

    if let Some(rest) = trimmed.strip_prefix("Cookie:").or_else(|| trimmed.strip_prefix("cookie:")) {
        return rest.trim().to_owned();
    }

    trimmed.to_owned()
}

fn parse_cookie_map(cookie: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for part in cookie.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if !key.is_empty() && !val.is_empty() {
                map.insert(key.to_owned(), val.to_owned());
            }
        }
    }
    map
}

fn extract_sapisid(cookie: &str) -> Option<String> {
    let map = parse_cookie_map(cookie);
    map.get("SAPISID")
        .or_else(|| map.get("__Secure-3PAPISID"))
        .or_else(|| map.get("__Secure-1PAPISID"))
        .cloned()
}

fn build_sapisidhash_header(sapisid: &str) -> String {
    let ts = now_secs();
    let msg = format!("{ts} {sapisid} https://music.youtube.com");
    let hash = sha1_hex(msg.as_bytes());
    format!("SAPISIDHASH {ts}_{hash}")
}

fn ytm_auth_client_ctx() -> Value {
    serde_json::json!({
        "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": "1.20240724.01.00",
            "hl": "vi",
            "gl": "VN"
        }
    })
}

async fn ytm_post(endpoint: &str, mut payload: Value, auth: &YtmAuthData) -> Result<Value, String> {
    let sapisid = extract_sapisid(&auth.cookie)
        .ok_or_else(|| "Cookie thiếu SAPISID hoặc __Secure-3PAPISID (chưa đăng nhập YouTube Music).".to_owned())?;
    if let Some(obj) = payload.as_object_mut() {
        obj.entry("context").or_insert_with(ytm_auth_client_ctx);
    }

    let url = format!("https://music.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false");
    let auth_header = build_sapisidhash_header(&sapisid);
    let auth_user = if auth.auth_user.trim().is_empty() {
        "0"
    } else {
        auth.auth_user.trim()
    };

    let resp = HTTP_CLIENT
        .post(&url)
        .header("Cookie", &auth.cookie)
        .header("Authorization", auth_header)
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .header("X-Origin", "https://music.youtube.com")
        .header("X-Goog-AuthUser", auth_user)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Lỗi mạng: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("YouTube Music trả về HTTP {}", resp.status()));
    }
    resp.json::<Value>()
        .await
        .map_err(|e| format!("Lỗi đọc JSON: {e}"))
}

fn update_status_fields(f: impl FnOnce(&mut YtmStatus)) {
    {
        let mut st = STATUS.lock();
        f(&mut st);
        st.bridge_port = BRIDGE_PORT;
    }
    let json = serde_json::to_string(&get_status()).unwrap_or_else(|_| "{}".into());
    emit_event("ytm_status_changed", &json);
}

pub fn init_and_start() {
    let loaded = AUTH_DATA.lock().clone();
    if let Some(a) = loaded {
        update_status_fields(|st| {
            st.is_connected = true;
            st.account_name = a.account_name;
            st.account_email = a.account_email;
            st.message = "Đã kết nối YouTube Music".to_owned();
        });
        RUNTIME.spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let _ = sync_all_async().await;
        });
    }
    start_local_bridge();
}

pub fn get_status() -> YtmStatus {
    let mut st = STATUS.lock().clone();
    st.is_connected = AUTH_DATA.lock().is_some();
    st.is_syncing = IS_SYNCING.load(Ordering::Relaxed);
    st.bridge_port = BRIDGE_PORT;
    st
}

pub fn disconnect() {
    *AUTH_DATA.lock() = None;
    save_auth_to_disk(None);
    update_status_fields(|st| {
        st.is_connected = false;
        st.is_syncing = false;
        st.account_name.clear();
        st.account_email.clear();
        st.last_sync_iso.clear();
        st.liked_count = 0;
        st.playlist_count = 0;
        st.message = "Đã ngắt kết nối YouTube Music".to_owned();
    });
}

pub fn connect_with_cookie_async(raw_cookie: String, auth_user: String, hint_name: String, hint_email: String) -> Result<YtmStatus, String> {
    RUNTIME.block_on(connect_with_cookie_inner(raw_cookie, auth_user, hint_name, hint_email))
}

async fn connect_with_cookie_inner(
    raw_cookie: String,
    auth_user: String,
    hint_name: String,
    hint_email: String,
) -> Result<YtmStatus, String> {
    let cookie = normalize_cookie_input(&raw_cookie);
    if extract_sapisid(&cookie).is_none() {
        return Err("Cookie không hợp lệ: không tìm thấy SAPISID / __Secure-3PAPISID. Hãy chắc chắn bạn đã đăng nhập music.youtube.com.".to_owned());
    }

    let mut auth = YtmAuthData {
        cookie,
        auth_user: if auth_user.trim().is_empty() { "0".into() } else { auth_user.trim().to_owned() },
        account_name: hint_name.trim().to_owned(),
        account_email: hint_email.trim().to_owned(),
        connected_epoch: now_secs(),
    };

    // Validate with YouTube Music account_menu + fallback liked_playlists
    if let Ok(menu) = ytm_post("account/account_menu", serde_json::json!({}), &auth).await {
        let mut headers = Vec::new();
        collect_key(&menu, "activeAccountHeaderRenderer", &mut headers);
        if let Some(hdr) = headers.first() {
            let name = extract_runs(&hdr["accountName"]);
            let email = extract_runs(&hdr["email"]);
            if !name.is_empty() {
                auth.account_name = name;
            }
            if !email.is_empty() {
                auth.account_email = email;
            }
        }
    }

    // Verify we can actually browse personalized library
    let _check = ytm_post(
        "browse",
        serde_json::json!({ "browseId": "FEmusic_liked_playlists" }),
        &auth,
    )
    .await?;

    if auth.account_name.is_empty() {
        auth.account_name = if !auth.account_email.is_empty() {
            auth.account_email.clone()
        } else {
            "Tài khoản YouTube Music".to_owned()
        };
    }

    *AUTH_DATA.lock() = Some(auth.clone());
    save_auth_to_disk(Some(&auth));

    update_status_fields(|st| {
        st.is_connected = true;
        st.account_name = auth.account_name.clone();
        st.account_email = auth.account_email.clone();
        st.message = "Đã kết nối! Đang đồng bộ thư viện YouTube Music...".to_owned();
    });

    RUNTIME.spawn(async move {
        let _ = sync_all_async().await;
    });

    Ok(get_status())
}

pub fn sync_now_async() {
    RUNTIME.spawn(async {
        let _ = sync_all_async().await;
    });
}

pub async fn sync_all_async() -> Result<YtmStatus, String> {
    let Some(auth) = AUTH_DATA.lock().clone() else {
        return Err("Chưa kết nối YouTube Music.".to_owned());
    };
    if IS_SYNCING.swap(true, Ordering::SeqCst) {
        return Ok(get_status());
    }
    update_status_fields(|st| {
        st.is_syncing = true;
        st.message = "Đang đồng bộ Liked Music, Playlists và Lịch sử từ YouTube Music...".to_owned();
    });

    let result: Result<(usize, usize), String> = async {
        // 1. Sync Liked Music (FEmusic_liked_videos)
        let mut liked_items = Vec::new();
        if let Ok(liked_val) = ytm_post(
            "browse",
            serde_json::json!({ "browseId": "FEmusic_liked_videos" }),
            &auth,
        )
        .await
        {
            liked_items = parse_responsive_tracks(&liked_val, 250);
        }

        // 2. Sync YTM History (FEmusic_history)
        let mut hist_items = Vec::new();
        if let Ok(hist_val) = ytm_post(
            "browse",
            serde_json::json!({ "browseId": "FEmusic_history" }),
            &auth,
        )
        .await
        {
            hist_items = parse_responsive_tracks(&hist_val, 120);
        }

        // 3. Sync User Playlists (FEmusic_liked_playlists)
        let mut playlists_to_merge: Vec<UserPlaylist> = Vec::new();
        if let Ok(pls_val) = ytm_post(
            "browse",
            serde_json::json!({ "browseId": "FEmusic_liked_playlists" }),
            &auth,
        )
        .await
        {
            let pl_metas = parse_ytm_playlist_cards(&pls_val, 40);
            for (raw_browse_id, pl_name) in pl_metas {
                let clean_id = raw_browse_id.strip_prefix("VL").unwrap_or(&raw_browse_id);
                if clean_id.eq_ignore_ascii_case("LM") || clean_id.eq_ignore_ascii_case("SE") {
                    continue;
                }
                if let Ok(pl_detail) = ytm_post(
                    "browse",
                    serde_json::json!({ "browseId": raw_browse_id }),
                    &auth,
                )
                .await
                {
                    let tracks = parse_responsive_tracks(&pl_detail, 200);
                    if !tracks.is_empty() {
                        playlists_to_merge.push(UserPlaylist {
                            id: format!("ytm_{clean_id}"),
                            name: format!("[YTM] {pl_name}"),
                            created_at: now_secs(),
                            items: tracks,
                        });
                    }
                }
            }
        }

        SUPPRESS_MUTATIONS.store(true, Ordering::SeqCst);
        let liked_count = liked_items.len();
        if !liked_items.is_empty() {
            storage::favorites_merge(&liked_items);
        }
        if !hist_items.is_empty() {
            storage::history_merge(&hist_items, &[]);
        }
        let pl_count = playlists_to_merge.len();
        for pl in playlists_to_merge {
            storage::playlists_add_or_merge(pl);
        }
        SUPPRESS_MUTATIONS.store(false, Ordering::SeqCst);

        Ok((liked_count, pl_count))
    }
    .await;

    IS_SYNCING.store(false, Ordering::SeqCst);
    match result {
        Ok((liked_count, pl_count)) => {
            let now_iso = chrono::Utc::now().to_rfc3339();
            update_status_fields(|st| {
                st.is_syncing = false;
                st.liked_count = liked_count;
                st.playlist_count = pl_count;
                st.last_sync_iso = now_iso;
                st.message = format!("Đã đồng bộ {liked_count} bài thích & {pl_count} playlist YouTube Music");
            });
            emit_event("ytm_library_synced", "{}");
            Ok(get_status())
        }
        Err(e) => {
            update_status_fields(|st| {
                st.is_syncing = false;
                st.message = format!("Lỗi đồng bộ YTM: {e}");
            });
            Err(e)
        }
    }
}

pub async fn fetch_personalized_discovery() -> DiscoveryFeedResult {
    let Some(auth) = AUTH_DATA.lock().clone() else {
        return youtube::get_discovery_feed().await;
    };

    let home_fut = ytm_post("browse", serde_json::json!({ "browseId": "FEmusic_home" }), &auth);
    let explore_fut = ytm_post("browse", serde_json::json!({ "browseId": "FEmusic_explore" }), &auth);
    let (home_res, explore_res) = tokio::join!(home_fut, explore_fut);

    let mut trending = Vec::new();
    let mut new_releases = Vec::new();
    let mut recommended = Vec::new();
    let mut artist_names = Vec::new();

    if let Ok(home) = home_res {
        let mut resp_tracks = parse_responsive_tracks(&home, 30);
        let two_row_tracks = parse_two_row_tracks(&home, 30);
        for t in two_row_tracks {
            if !resp_tracks.iter().any(|x| x.id.eq_ignore_ascii_case(&t.id)) {
                resp_tracks.push(t);
            }
        }
        for (idx, it) in resp_tracks.into_iter().enumerate() {
            if idx < 12 {
                recommended.push(it);
            } else if trending.len() < 12 {
                trending.push(it);
            }
        }
    }

    if let Ok(explore) = explore_res {
        let ex_tracks = parse_responsive_tracks(&explore, 16);
        let ex_two = parse_two_row_tracks(&explore, 16);
        for t in ex_tracks.into_iter().chain(ex_two.into_iter()) {
            if new_releases.len() < 12 && !new_releases.iter().any(|x: &PlaylistItem| x.id.eq_ignore_ascii_case(&t.id)) {
                new_releases.push(t);
            }
        }
    }

    if recommended.is_empty() && trending.is_empty() && new_releases.is_empty() {
        return youtube::get_discovery_feed().await;
    }

    let fallback = if trending.is_empty() || new_releases.is_empty() {
        Some(youtube::get_discovery_feed().await)
    } else {
        None
    };

    if let Some(fb) = fallback {
        if trending.is_empty() {
            trending = fb.trending;
        }
        if new_releases.is_empty() {
            new_releases = fb.new_releases;
        }
        if recommended.is_empty() {
            recommended = fb.recommended;
        }
    }

    for it in recommended.iter().chain(trending.iter()) {
        if !it.author.trim().is_empty()
            && !it.author.eq_ignore_ascii_case("Various Artists")
            && !artist_names.iter().any(|n: &String| n.eq_ignore_ascii_case(&it.author))
        {
            artist_names.push(it.author.clone());
            if artist_names.len() >= 6 {
                break;
            }
        }
    }

    let mut artists: Vec<ArtistItem> = Vec::new();
    for name in artist_names {
        for a in youtube::search_artists(&name, 1).await {
            if !artists.iter().any(|x| x.id.eq_ignore_ascii_case(&a.id)) {
                artists.push(a);
            }
        }
    }

    DiscoveryFeedResult {
        trending,
        new_releases,
        artists,
        recommended,
    }
}

pub async fn fetch_ytm_radio(video_id: &str) -> Vec<PlaylistItem> {
    let vid = video_id.trim();
    if vid.is_empty() {
        return Vec::new();
    }
    let payload = serde_json::json!({
        "videoId": vid,
        "playlistId": format!("RDAMVM{vid}"),
        "isAudioOnly": true,
        "context": ytm_auth_client_ctx()
    });

    let val_opt = if let Some(auth) = AUTH_DATA.lock().clone() {
        ytm_post("next", payload.clone(), &auth).await.ok()
    } else {
        None
    };

    let root = match val_opt {
        Some(v) => v,
        None => {
            let Ok(resp) = HTTP_CLIENT
                .post("https://music.youtube.com/youtubei/v1/next?prettyPrint=false")
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/")
                .json(&payload)
                .send()
                .await
            else {
                return Vec::new();
            };
            let Ok(v) = resp.json::<Value>().await else {
                return Vec::new();
            };
            v
        }
    };

    let mut renderers = Vec::new();
    collect_key(&root, "playlistPanelVideoRenderer", &mut renderers);
    let mut out = Vec::new();
    for r in renderers {
        let Some(id) = r.get("videoId").and_then(|x| x.as_str()) else {
            continue;
        };
        if id.len() != 11 {
            continue;
        }
        let title = extract_runs(&r["title"]);
        if title.trim().is_empty() {
            continue;
        }
        let author = extract_runs(&r["shortBylineText"]);
        let dur_txt = extract_runs(&r["lengthText"]);
        let dur = youtube::parse_duration_str(&dur_txt);
        if !out.iter().any(|x: &PlaylistItem| x.id.eq_ignore_ascii_case(id)) {
            out.push(PlaylistItem {
                id: id.to_owned(),
                title,
                author: if author.is_empty() {
                    youtube::extract_smart_artist_from_title(&extract_runs(&r["title"]))
                } else {
                    author
                },
                duration_seconds: dur,
            });
        }
        if out.len() >= 30 {
            break;
        }
    }
    out
}

pub fn on_local_favorite_changed(video_id: &str, is_favorite: bool) {
    if SUPPRESS_MUTATIONS.load(Ordering::Relaxed) || video_id.trim().is_empty() {
        return;
    }
    let Some(auth) = AUTH_DATA.lock().clone() else {
        return;
    };
    let vid = video_id.to_owned();
    RUNTIME.spawn(async move {
        let endpoint = if is_favorite {
            "like/like"
        } else {
            "like/removelike"
        };
        let _ = ytm_post(
            endpoint,
            serde_json::json!({ "target": { "videoId": vid } }),
            &auth,
        )
        .await;
    });
}

pub fn on_local_playlist_track_added(playlist_id: &str, video_id: &str) {
    if SUPPRESS_MUTATIONS.load(Ordering::Relaxed) || video_id.trim().is_empty() {
        return;
    }
    let Some(ytm_pl_id) = playlist_id.strip_prefix("ytm_") else {
        return;
    };
    let Some(auth) = AUTH_DATA.lock().clone() else {
        return;
    };
    let pl_id = ytm_pl_id.to_owned();
    let vid = video_id.to_owned();
    RUNTIME.spawn(async move {
        let _ = ytm_post(
            "browse/edit_playlist",
            serde_json::json!({
                "playlistId": pl_id,
                "actions": [{
                    "action": "ACTION_ADD_VIDEO",
                    "addedVideoId": vid
                }]
            }),
            &auth,
        )
        .await;
    });
}

pub fn on_local_playlist_track_removed(playlist_id: &str, video_id: &str) {
    if SUPPRESS_MUTATIONS.load(Ordering::Relaxed) || video_id.trim().is_empty() {
        return;
    }
    let Some(ytm_pl_id) = playlist_id.strip_prefix("ytm_") else {
        return;
    };
    let Some(auth) = AUTH_DATA.lock().clone() else {
        return;
    };
    let pl_id = ytm_pl_id.to_owned();
    let vid = video_id.to_owned();
    RUNTIME.spawn(async move {
        let browse_id = if pl_id.starts_with("VL") {
            pl_id.clone()
        } else {
            format!("VL{pl_id}")
        };
        let Ok(detail) = ytm_post("browse", serde_json::json!({ "browseId": browse_id }), &auth).await else {
            return;
        };
        let mut items = Vec::new();
        collect_key(&detail, "musicResponsiveListItemRenderer", &mut items);
        for item in items {
            let item_vid = find_str(item, "videoId").unwrap_or("");
            if item_vid.eq_ignore_ascii_case(&vid) {
                if let Some(set_vid) = find_str(item, "setVideoId") {
                    let _ = ytm_post(
                        "browse/edit_playlist",
                        serde_json::json!({
                            "playlistId": pl_id,
                            "actions": [{
                                "action": "ACTION_REMOVE_VIDEO",
                                "removedVideoId": vid,
                                "setVideoId": set_vid
                            }]
                        }),
                        &auth,
                    )
                    .await;
                }
                break;
            }
        }
    });
}

fn start_local_bridge() {
    if BRIDGE_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("kahoii-ytm-bridge".into())
        .spawn(move || {
            let Ok(listener) = TcpListener::bind(("127.0.0.1", BRIDGE_PORT)) else {
                return;
            };
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || handle_bridge_conn(stream));
            }
        })
        .ok();
}

fn handle_bridge_conn(mut stream: std::net::TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 2048];
    let mut header_end = None;
    let mut content_len: usize = 0;

    loop {
        let Ok(n) = stream.read(&mut tmp) else {
            break;
        };
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let hdr_text = String::from_utf8_lossy(&buf[..pos]);
                for line in hdr_text.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse::<usize>().unwrap_or(0);
                        }
                    }
                }
            }
        }
        if let Some(hend) = header_end {
            if buf.len() >= hend + content_len {
                break;
            }
        }
        if buf.len() > 262_144 {
            break;
        }
    }

    let Some(hend) = header_end else {
        return;
    };
    let req_line = String::from_utf8_lossy(&buf[..hend])
        .lines()
        .next()
        .unwrap_or("")
        .to_owned();
    let body_bytes = &buf[hend..(hend + content_len).min(buf.len())];

    if req_line.starts_with("OPTIONS ") {
        let resp = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(resp.as_bytes());
        return;
    }

    let (status_line, json_body) = if req_line.starts_with("GET /ping") {
        (
            "200 OK",
            serde_json::json!({
                "ok": true,
                "app": "KahoiiMusic",
                "ytmConnected": AUTH_DATA.lock().is_some()
            })
            .to_string(),
        )
    } else if req_line.starts_with("POST /ytm-connect") {
        let body_str = String::from_utf8_lossy(body_bytes);
        match serde_json::from_str::<BridgeConnectBody>(&body_str) {
            Ok(parsed) => match RUNTIME.block_on(connect_with_cookie_inner(
                parsed.cookie,
                parsed.auth_user,
                parsed.account_name,
                parsed.account_email,
            )) {
                Ok(st) => (
                    "200 OK",
                    serde_json::json!({ "ok": true, "status": st }).to_string(),
                ),
                Err(err) => (
                    "400 Bad Request",
                    serde_json::json!({ "ok": false, "error": err }).to_string(),
                ),
            },
            Err(e) => (
                "400 Bad Request",
                serde_json::json!({ "ok": false, "error": format!("JSON lỗi: {e}") }).to_string(),
            ),
        }
    } else {
        (
            "404 Not Found",
            serde_json::json!({ "ok": false, "error": "Not found" }).to_string(),
        )
    };

    let resp = format!(
        "HTTP/1.1 {status_line}\r\nContent-Type: application/json; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
        json_body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
}

// ---------- YTM JSON Parsing Helpers ----------

fn collect_key<'a>(val: &'a Value, target_key: &str, out: &mut Vec<&'a Value>) {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                if k == target_key {
                    out.push(v);
                }
                collect_key(v, target_key, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_key(v, target_key, out);
            }
        }
        _ => {}
    }
}

fn find_str<'a>(val: &'a Value, target_key: &str) -> Option<&'a str> {
    match val {
        Value::Object(map) => {
            if let Some(v) = map.get(target_key).and_then(|x| x.as_str()) {
                return Some(v);
            }
            for v in map.values() {
                if let Some(found) = find_str(v, target_key) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(found) = find_str(v, target_key) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_runs(val: &Value) -> String {
    if let Some(s) = val.get("simpleText").and_then(|x| x.as_str()) {
        return s.trim().to_owned();
    }
    if let Some(runs) = val.get("runs").and_then(|x| x.as_array()) {
        let mut out = String::new();
        for r in runs {
            if let Some(t) = r.get("text").and_then(|x| x.as_str()) {
                out.push_str(t);
            }
        }
        return out.trim().to_owned();
    }
    String::new()
}

fn parse_responsive_tracks(root: &Value, max_items: usize) -> Vec<PlaylistItem> {
    let mut renderers = Vec::new();
    collect_key(root, "musicResponsiveListItemRenderer", &mut renderers);
    let mut out = Vec::new();

    for item in renderers {
        if out.len() >= max_items {
            break;
        }
        let Some(vid) = find_str(item, "videoId") else {
            continue;
        };
        if vid.len() != 11 {
            continue;
        }
        let Some(cols) = item.get("flexColumns").and_then(|x| x.as_array()) else {
            continue;
        };
        let title = cols
            .first()
            .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
            .map(|r| extract_runs(&r["text"]))
            .unwrap_or_default();
        if title.trim().is_empty() {
            continue;
        }

        let mut author = String::new();
        if let Some(runs) = cols
            .get(1)
            .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
            .and_then(|r| r.pointer("/text/runs"))
            .and_then(|x| x.as_array())
        {
            for r in runs {
                let txt = r.get("text").and_then(|x| x.as_str()).unwrap_or("").trim();
                if txt.is_empty() || txt == "•" || txt == "," || txt == "&" || DUR_RE.is_match(txt) {
                    continue;
                }
                let has_artist_nav = r
                    .pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
                    .and_then(|x| x.as_str())
                    .map(|p| p.contains("ARTIST"))
                    .unwrap_or(false);
                if has_artist_nav || author.is_empty() {
                    author = txt.to_owned();
                    if has_artist_nav {
                        break;
                    }
                }
            }
        }
        if author.is_empty() {
            author = youtube::extract_smart_artist_from_title(&title);
        }

        let mut dur_sec = 0;
        let mut fixed = Vec::new();
        collect_key(item, "musicResponsiveListItemFixedColumnRenderer", &mut fixed);
        for f in fixed {
            let txt = extract_runs(&f["text"]);
            if DUR_RE.is_match(txt.trim()) {
                dur_sec = youtube::parse_duration_str(&txt);
                break;
            }
        }
        if dur_sec == 0 {
            for col in cols.iter().skip(1) {
                if let Some(runs) = col
                    .pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
                    .and_then(|x| x.as_array())
                {
                    for r in runs {
                        let txt = r.get("text").and_then(|x| x.as_str()).unwrap_or("").trim();
                        if DUR_RE.is_match(txt) {
                            dur_sec = youtube::parse_duration_str(txt);
                            break;
                        }
                    }
                }
                if dur_sec > 0 {
                    break;
                }
            }
        }

        if !out.iter().any(|x: &PlaylistItem| x.id.eq_ignore_ascii_case(vid)) {
            out.push(PlaylistItem {
                id: vid.to_owned(),
                title,
                author,
                duration_seconds: dur_sec,
            });
        }
    }
    out
}

fn parse_two_row_tracks(root: &Value, max_items: usize) -> Vec<PlaylistItem> {
    let mut renderers = Vec::new();
    collect_key(root, "musicTwoRowItemRenderer", &mut renderers);
    let mut out = Vec::new();
    for item in renderers {
        if out.len() >= max_items {
            break;
        }
        let Some(vid) = item
            .pointer("/navigationEndpoint/watchEndpoint/videoId")
            .and_then(|x| x.as_str())
        else {
            continue;
        };
        if vid.len() != 11 {
            continue;
        }
        let title = extract_runs(&item["title"]);
        if title.trim().is_empty() {
            continue;
        }
        let mut author = String::new();
        if let Some(runs) = item.pointer("/subtitle/runs").and_then(|x| x.as_array()) {
            for r in runs {
                let txt = r.get("text").and_then(|x| x.as_str()).unwrap_or("").trim();
                if !txt.is_empty()
                    && txt != "•"
                    && !txt.eq_ignore_ascii_case("Bài hát")
                    && !txt.eq_ignore_ascii_case("Song")
                    && !txt.eq_ignore_ascii_case("Video")
                {
                    author = txt.to_owned();
                    break;
                }
            }
        }
        if !out.iter().any(|x: &PlaylistItem| x.id.eq_ignore_ascii_case(vid)) {
            out.push(PlaylistItem {
                id: vid.to_owned(),
                title,
                author,
                duration_seconds: 0,
            });
        }
    }
    out
}

fn parse_ytm_playlist_cards(root: &Value, max_items: usize) -> Vec<(String, String)> {
    let mut renderers = Vec::new();
    collect_key(root, "musicTwoRowItemRenderer", &mut renderers);
    let mut out = Vec::new();
    for item in renderers {
        if out.len() >= max_items {
            break;
        }
        let bid = item
            .pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(|x| x.as_str())
            .unwrap_or("");
        if !(bid.starts_with("VL") || bid.starts_with("PL")) {
            continue;
        }
        let title = extract_runs(&item["title"]);
        if title.trim().is_empty() {
            continue;
        }
        if !out.iter().any(|(id, _): &(String, String)| id.eq_ignore_ascii_case(bid)) {
            out.push((bid.to_owned(), title));
        }
    }
    out
}
