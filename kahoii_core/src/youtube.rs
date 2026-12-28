use crate::models::{
    ArtistItem, ArtistProfileResult, PlaylistItem, PlaylistSearchItem, SearchResultBatch,
    StructuredSearchResult,
};
use crate::{emit_event, storage, RUNTIME};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct DiscoveryFeedResult {
    pub trending: Vec<PlaylistItem>,
    pub new_releases: Vec<PlaylistItem>,
    pub artists: Vec<ArtistItem>,
    pub recommended: Vec<PlaylistItem>,
}

static HTTP_CLIENT: Lazy<reqwest::Client> = Lazy::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .build()
        .expect("yt reqwest client")
});

struct CacheEntry {
    expire_at: Instant,
    items: Vec<PlaylistItem>,
    next_token: Option<String>,
}

static SEARCH_CACHE: Lazy<Mutex<HashMap<String, CacheEntry>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
static ARTIST_RESOLVE_CACHE: Lazy<Mutex<HashMap<String, String>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
static ARTIST_PENDING: Lazy<Mutex<HashSet<String>>> = Lazy::new(|| Mutex::new(HashSet::new()));
static ARTIST_SEM: Lazy<Semaphore> = Lazy::new(|| Semaphore::new(3));

static NON_SONG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(top\s*\d+|tuyển\s*tập|liên\s*khúc|nonstop|mashup\s*\d+|1\s*giờ|1\s*hour|best\s+songs|nhạc\s+tổng\s+hợp|playlist\s+nhạc)\b").unwrap()
});
static STRIP_TAGS_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\s*[\(\[](?:Official\s*(?:MV|Video|Audio|Lyric\s*Video)|MV|Lyrics?|Audio|HD|4K|Vietsub|Engsub)[^\)\]]*[\)\]]").unwrap()
});
static DASH_ARTIST_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^([^\-–—|/]{2,40}?)\s+[\-–—]\s+.+$").unwrap());
static SLASH_ARTIST_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^.+\s+/\s+([^/|]{2,40})$").unwrap());
static COV_ARTIST_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(?:covered\s+by|cover\s+by|by)\s+([^|\(\[\-]{2,35})").unwrap());
static W_H_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"=w\d+-h\d+").unwrap());
static DUR_ONLY_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d+:\d+(?::\d+)?$").unwrap());
static VIEWS_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^\d+[\s\u00a0]*(Tr|T|k|N|M|B)?\s*(lượt|views|plays)").unwrap()
});
static VOCAL_DESC_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:vocal|artist|singer|ca sĩ|trình bày|cover by|performed by)\s*[:：]\s*([^|,\r\n]{2,50})").unwrap()
});

pub fn parse_duration_str(text: &str) -> i32 {
    let t = text.trim();
    if t.is_empty() {
        return 0;
    }
    let parts: Vec<&str> = t.split(':').collect();
    match parts.len() {
        2 => {
            let m = parts[0].trim().parse::<i32>().unwrap_or(0);
            let s = parts[1].trim().parse::<i32>().unwrap_or(0);
            m * 60 + s
        }
        3 => {
            let h = parts[0].trim().parse::<i32>().unwrap_or(0);
            let m = parts[1].trim().parse::<i32>().unwrap_or(0);
            let s = parts[2].trim().parse::<i32>().unwrap_or(0);
            h * 3600 + m * 60 + s
        }
        _ => 0,
    }
}

pub fn extract_smart_artist_from_title(title: &str) -> String {
    if title.trim().is_empty() {
        return String::new();
    }
    let cleaned = STRIP_TAGS_RE.replace_all(title, "").trim().to_owned();
    if let Some(c) = DASH_ARTIST_RE.captures(&cleaned) {
        return c[1].trim().to_owned();
    }
    if let Some(c) = SLASH_ARTIST_RE.captures(&cleaned) {
        return c[1].trim().to_owned();
    }
    if let Some(c) = COV_ARTIST_RE.captures(&cleaned) {
        return c[1].trim().to_owned();
    }
    String::new()
}

fn is_compilation_or_non_song(title: &str, dur: i32) -> bool {
    dur > 720 || (!title.trim().is_empty() && NON_SONG_RE.is_match(title))
}

fn web_client_ctx() -> Value {
    serde_json::json!({
        "client": {
            "clientName": "WEB",
            "clientVersion": "2.20240101.00.00",
            "hl": "vi",
            "gl": "VN"
        }
    })
}

fn ytm_client_ctx() -> Value {
    serde_json::json!({
        "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": "1.20240101.01.00",
            "hl": "vi",
            "gl": "VN"
        }
    })
}

fn extract_runs_text(val: &Value) -> String {
    if let Some(s) = val.get("simpleText").and_then(|x| x.as_str()) {
        return s.to_owned();
    }
    if let Some(runs) = val.get("runs").and_then(|x| x.as_array()) {
        let mut out = String::new();
        for r in runs {
            if let Some(t) = r.get("text").and_then(|x| x.as_str()) {
                out.push_str(t);
            }
        }
        return out;
    }
    String::new()
}

fn extract_best_thumb(val: &Value) -> String {
    if let Some(arr) = val
        .get("thumbnails")
        .or_else(|| val.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails"))
        .and_then(|x| x.as_array())
    {
        if let Some(u) = arr.last().and_then(|x| x.get("url")).and_then(|x| x.as_str()) {
            return W_H_RE.replace_all(u, "=w240-h240").into_owned();
        }
    }
    String::new()
}

fn collect_objects_by_key<'a>(val: &'a Value, target_key: &str, out: &mut Vec<&'a Value>) {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                if k == target_key {
                    out.push(v);
                }
                collect_objects_by_key(v, target_key, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_objects_by_key(v, target_key, out);
            }
        }
        _ => {}
    }
}

fn find_first_str<'a>(val: &'a Value, target_key: &str) -> Option<&'a str> {
    match val {
        Value::Object(map) => {
            if let Some(v) = map.get(target_key).and_then(|x| x.as_str()) {
                return Some(v);
            }
            for v in map.values() {
                if let Some(found) = find_first_str(v, target_key) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(found) = find_first_str(v, target_key) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn parse_web_search_items(root: &Value, max_results: usize) -> Vec<PlaylistItem> {
    let mut renderers = Vec::new();
    collect_objects_by_key(root, "videoRenderer", &mut renderers);
    let mut results = Vec::new();
    for r in renderers {
        if results.len() >= max_results {
            break;
        }
        let Some(vid) = r.get("videoId").and_then(|x| x.as_str()) else {
            continue;
        };
        if vid.len() != 11 {
            continue;
        }
        let title = extract_runs_text(&r["title"]);
        let title = if title.is_empty() {
            "Bài hát".to_owned()
        } else {
            title
        };
        let mut author = extract_runs_text(&r["longBylineText"]);
        if author.is_empty() {
            author = extract_runs_text(&r["ownerText"]);
        }
        if author.is_empty() {
            author = extract_runs_text(&r["shortBylineText"]);
        }
        let dur_txt = extract_runs_text(&r["lengthText"]);
        let dur = parse_duration_str(&dur_txt);

        if !results
            .iter()
            .any(|x: &PlaylistItem| x.id.eq_ignore_ascii_case(vid))
        {
            results.push(PlaylistItem {
                id: vid.to_owned(),
                title,
                author,
                duration_seconds: dur,
            });
        }
    }
    results
}

pub async fn search_batch(query: &str, continuation_token: Option<&str>) -> SearchResultBatch {
    let mut batch = SearchResultBatch::default();
    let q = query.trim();
    if q.is_empty() && continuation_token.map(|s| s.trim().is_empty()).unwrap_or(true) {
        return batch;
    }

    if continuation_token.is_none() {
        let cache = SEARCH_CACHE.lock();
        if let Some(entry) = cache.get(&q.to_ascii_lowercase()) {
            if entry.expire_at > Instant::now() && !entry.items.is_empty() {
                batch.items = entry.items.clone();
                batch.next_continuation_token = entry.next_token.clone();
                return batch;
            }
        }
    }

    let target_min = if continuation_token.is_none() { 35 } else { 20 };
    let mut cur_token = continuation_token.map(|s| s.to_owned());
    let mut hops = 0;

    while batch.items.len() < target_min && hops < 3 {
        hops += 1;
        let payload = if let Some(ref tok) = cur_token {
            serde_json::json!({ "continuation": tok, "context": web_client_ctx() })
        } else {
            serde_json::json!({ "query": q, "context": web_client_ctx() })
        };

        let Ok(resp) = HTTP_CLIENT
            .post("https://www.youtube.com/youtubei/v1/search")
            .json(&payload)
            .send()
            .await
        else {
            break;
        };
        if !resp.status().is_success() {
            break;
        }
        let Ok(root) = resp.json::<Value>().await else {
            break;
        };

        for it in parse_web_search_items(&root, 40) {
            if !batch.items.iter().any(|x| x.id.eq_ignore_ascii_case(&it.id)) {
                batch.items.push(it);
            }
        }

        let mut tokens = Vec::new();
        collect_objects_by_key(&root, "continuationCommand", &mut tokens);
        cur_token = tokens
            .into_iter()
            .find_map(|c| c.get("token").and_then(|t| t.as_str()).map(|s| s.to_owned()));
        batch.next_continuation_token = cur_token.clone();
        if cur_token.is_none() {
            break;
        }
    }

    if continuation_token.is_none() && !batch.items.is_empty() {
        let mut cache = SEARCH_CACHE.lock();
        if cache.len() > 60 {
            cache.clear();
        }
        cache.insert(
            q.to_ascii_lowercase(),
            CacheEntry {
                expire_at: Instant::now() + Duration::from_secs(300),
                items: batch.items.clone(),
                next_token: batch.next_continuation_token.clone(),
            },
        );
    }

    batch
}

async fn post_ytm_search(query: &str, params: &str) -> Option<Value> {
    let payload = serde_json::json!({
        "query": query.trim(),
        "params": params,
        "context": ytm_client_ctx()
    });
    let resp = HTTP_CLIENT
        .post("https://music.youtube.com/youtubei/v1/search")
        .header("Referer", "https://music.youtube.com/")
        .header("Origin", "https://music.youtube.com")
        .json(&payload)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<Value>().await.ok()
}

pub async fn search_artists(query: &str, max_results: usize) -> Vec<ArtistItem> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let Some(root) = post_ytm_search(query, "EgWKAQIgAWoSEAUQAxAJEAQQChAVEBAQERAO").await else {
        return Vec::new();
    };

    let mut items = Vec::new();
    collect_objects_by_key(&root, "musicResponsiveListItemRenderer", &mut items);

    let mut out = Vec::new();
    for item in items {
        if out.len() >= max_results {
            break;
        }
        let Some(bid) = find_first_str(item, "browseId") else {
            continue;
        };
        if !bid.starts_with("UC") {
            continue;
        }
        let cols = match item.get("flexColumns").and_then(|c| c.as_array()) {
            Some(c) => c,
            None => continue,
        };
        let name = cols
            .first()
            .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
            .map(|r| extract_runs_text(&r["text"]))
            .unwrap_or_default();
        if name.trim().is_empty() {
            continue;
        }
        let mut sub_text = String::new();
        if let Some(c1) = cols
            .get(1)
            .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        {
            if let Some(runs) = c1.pointer("/text/runs").and_then(|r| r.as_array()) {
                for r in runs {
                    let txt = r.get("text").and_then(|t| t.as_str()).unwrap_or("").trim();
                    let low = txt.to_ascii_lowercase();
                    if low.contains("người đăng ký") || low.contains("subscribers") || low.contains("sub") {
                        sub_text = txt.to_owned();
                        break;
                    }
                }
            }
        }
        let thumb_url = extract_best_thumb(item);
        if !out.iter().any(|a: &ArtistItem| a.id.eq_ignore_ascii_case(bid)) {
            out.push(ArtistItem {
                id: bid.to_owned(),
                name,
                subscribers: sub_text,
                thumbnail_url: thumb_url,
            });
        }
    }
    out
}

pub async fn search_songs_ytm(query: &str, max_results: usize) -> Vec<PlaylistItem> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let Some(root) = post_ytm_search(query, "EgWKAQIIAWoSEAUQAxAJEAQQChAVEBAQERAO").await else {
        return Vec::new();
    };

    let mut items = Vec::new();
    collect_objects_by_key(&root, "musicResponsiveListItemRenderer", &mut items);

    let mut out = Vec::new();
    for item in items {
        if out.len() >= max_results {
            break;
        }
        let Some(vid) = find_first_str(item, "videoId") else {
            continue;
        };
        if vid.len() != 11 {
            continue;
        }
        let Some(cols) = item.get("flexColumns").and_then(|c| c.as_array()) else {
            continue;
        };
        let title = cols
            .first()
            .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
            .map(|r| extract_runs_text(&r["text"]))
            .unwrap_or_default();
        if title.trim().is_empty() {
            continue;
        }
        let mut author = String::new();
        let mut dur_sec = 0;
        if let Some(c1) = cols
            .get(1)
            .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        {
            if let Some(runs) = c1.pointer("/text/runs").and_then(|r| r.as_array()) {
                for r in runs {
                    let txt = r.get("text").and_then(|t| t.as_str()).unwrap_or("").trim();
                    if txt.is_empty()
                        || matches!(txt, "•" | "·" | "," | "Bài hát" | "Song" | "Video")
                    {
                        continue;
                    }
                    if DUR_ONLY_RE.is_match(txt) {
                        dur_sec = parse_duration_str(txt);
                        continue;
                    }
                    if author.is_empty() && !VIEWS_RE.is_match(txt) {
                        author = txt.to_owned();
                    }
                }
            }
        }
        if is_compilation_or_non_song(&title, dur_sec) {
            continue;
        }
        if author.is_empty() {
            author = extract_smart_artist_from_title(&title);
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

pub async fn search_playlists(query: &str, max_results: usize) -> Vec<PlaylistSearchItem> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let Some(root) = post_ytm_search(query, "EgeKAQQoAEABahIQBRADEAkQBBAKEBUQEBAREA4%3D").await else {
        return Vec::new();
    };

    let mut items = Vec::new();
    collect_objects_by_key(&root, "musicResponsiveListItemRenderer", &mut items);

    let mut out = Vec::new();
    for item in items {
        if out.len() >= max_results {
            break;
        }
        let pl_id = find_first_str(item, "browseId")
            .or_else(|| find_first_str(item, "playlistId"))
            .unwrap_or("");
        if !(pl_id.starts_with("VL")
            || pl_id.starts_with("PL")
            || pl_id.starts_with("OLAK")
            || pl_id.starts_with("RDCLAK"))
        {
            continue;
        }
        let Some(cols) = item.get("flexColumns").and_then(|c| c.as_array()) else {
            continue;
        };
        let title = cols
            .first()
            .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
            .map(|r| extract_runs_text(&r["text"]))
            .unwrap_or_default();
        if title.trim().is_empty() {
            continue;
        }
        let mut count_text = String::new();
        if let Some(c1) = cols
            .get(1)
            .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        {
            if let Some(runs) = c1.pointer("/text/runs").and_then(|r| r.as_array()) {
                for r in runs {
                    let txt = r.get("text").and_then(|t| t.as_str()).unwrap_or("").trim();
                    let low = txt.to_ascii_lowercase();
                    if low.contains("bài hát")
                        || low.contains("songs")
                        || low.contains("tracks")
                        || low.contains("video")
                    {
                        count_text = txt.to_owned();
                        break;
                    }
                }
            }
        }
        let thumb_url = extract_best_thumb(item);
        if !out
            .iter()
            .any(|p: &PlaylistSearchItem| p.id.eq_ignore_ascii_case(pl_id))
        {
            out.push(PlaylistSearchItem {
                id: pl_id.to_owned(),
                title,
                author: "YouTube Music".to_owned(),
                track_count_text: count_text,
                thumbnail_url: thumb_url,
            });
        }
    }
    out
}

pub async fn search_structured(query: &str) -> StructuredSearchResult {
    let (mut tracks, artists, playlists) = tokio::join!(
        search_songs_ytm(query, 30),
        search_artists(query, 10),
        search_playlists(query, 12)
    );

    let mut next_token = None;
    if tracks.len() < 8 {
        let fb = search_batch(query, None).await;
        for it in fb.items {
            if !is_compilation_or_non_song(&it.title, it.duration_seconds)
                && !tracks.iter().any(|x| x.id.eq_ignore_ascii_case(&it.id))
            {
                tracks.push(it);
            }
        }
        next_token = fb.next_continuation_token;
    }

    StructuredSearchResult {
        tracks,
        next_continuation_token: next_token,
        artists,
        playlists,
    }
}

pub async fn get_discovery_feed() -> DiscoveryFeedResult {
    let trending_queries = [
        "Nhạc trẻ Vpop hot",
        "Hit Vpop thịnh hành",
        "Nhạc Việt mới nổi bật",
        "Vpop top songs",
    ];
    let new_release_queries = [
        "Nhạc Vpop mới phát hành",
        "Bài hát Việt mới nhất",
        "Single Vpop mới",
    ];
    let artist_queries = [
        "Ca sĩ Việt Nam nổi bật",
        "Nghệ sĩ Vpop",
        "Ca sĩ trẻ Việt Nam",
    ];

    let seed = (chrono::Utc::now().timestamp_millis() as usize).wrapping_mul(2654435761);
    let q_trend = trending_queries[seed % trending_queries.len()];
    let q_new = new_release_queries[(seed >> 4) % new_release_queries.len()];
    let q_artist = artist_queries[(seed >> 8) % artist_queries.len()];

    let mut q_rec = "Nhạc chill acoustic Việt".to_owned();
    let favs = storage::favorites_get();
    let hist = storage::history_get();
    let pool = if !favs.is_empty() { favs } else { hist };
    if !pool.is_empty() {
        let sample = &pool[seed % pool.len().min(10)];
        let art = if !sample.author.trim().is_empty() {
            sample.author.clone()
        } else {
            extract_smart_artist_from_title(&sample.title)
        };
        if !art.trim().is_empty() && !art.eq_ignore_ascii_case("YouTube") {
            q_rec = art;
        }
    }

    let (trending, new_releases, recommended) = tokio::join!(
        search_songs_ytm(q_trend, 12),
        search_songs_ytm(q_new, 12),
        search_songs_ytm(&q_rec, 12)
    );

    let mut artist_names: Vec<String> = Vec::new();
    for it in trending.iter().chain(new_releases.iter()) {
        if !it.author.trim().is_empty()
            && !it.author.eq_ignore_ascii_case("Various Artists")
            && !artist_names.iter().any(|x| x.eq_ignore_ascii_case(&it.author))
        {
            artist_names.push(it.author.clone());
            if artist_names.len() >= 6 {
                break;
            }
        }
    }

    let mut artists: Vec<ArtistItem> = Vec::new();
    if !artist_names.is_empty() {
        let futs = artist_names.iter().map(|n| search_artists(n, 1));
        for list in futures_vec(futs).await {
            for a in list {
                if !artists.iter().any(|x| x.id.eq_ignore_ascii_case(&a.id)) {
                    artists.push(a);
                }
            }
        }
    } else {
        artists = search_artists(q_artist, 8).await;
    }

    DiscoveryFeedResult {
        trending,
        new_releases,
        artists,
        recommended,
    }
}

async fn futures_vec<F: std::future::Future>(iter: impl IntoIterator<Item = F>) -> Vec<F::Output> {
    let mut handles = Vec::new();
    for f in iter {
        handles.push(f);
    }
    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        out.push(h.await);
    }
    out
}

pub async fn get_artist_profile(artist: ArtistItem) -> ArtistProfileResult {
    let mut res = ArtistProfileResult {
        artist: ArtistItem {
            id: artist.id.clone(),
            name: if artist.name.trim().is_empty() {
                "Nghệ sĩ".into()
            } else {
                artist.name.clone()
            },
            subscribers: artist.subscribers.clone(),
            thumbnail_url: artist.thumbnail_url.clone(),
        },
        tracks: Vec::new(),
        playlists: Vec::new(),
    };

    if artist.id.trim().is_empty() || !artist.id.starts_with("UC") {
        return res;
    }

    let payload = serde_json::json!({
        "browseId": artist.id,
        "context": ytm_client_ctx()
    });
    let Ok(resp) = HTTP_CLIENT
        .post("https://music.youtube.com/youtubei/v1/browse")
        .header("Referer", "https://music.youtube.com/")
        .header("Origin", "https://music.youtube.com")
        .json(&payload)
        .send()
        .await
    else {
        return res;
    };
    if !resp.status().is_success() {
        return res;
    }
    let Ok(root) = resp.json::<Value>().await else {
        return res;
    };

    if res.artist.subscribers.trim().is_empty() {
        let mut subs = Vec::new();
        collect_objects_by_key(&root, "subscriberCountText", &mut subs);
        if let Some(s) = subs.first() {
            let txt = extract_runs_text(s);
            if !txt.is_empty() {
                res.artist.subscribers = txt;
            }
        }
    }

    let mut headers = Vec::new();
    collect_objects_by_key(&root, "musicImmersiveHeaderRenderer", &mut headers);
    collect_objects_by_key(&root, "musicVisualHeaderRenderer", &mut headers);
    if let Some(h) = headers.first() {
        let u = extract_best_thumb(h);
        if !u.is_empty() {
            res.artist.thumbnail_url = u;
        }
    }

    let mut songs_root = root.clone();
    let mut bottoms = Vec::new();
    collect_objects_by_key(&root, "bottomEndpoint", &mut bottoms);
    if let Some(be) = bottoms.first().and_then(|b| b.get("browseEndpoint")) {
        if let Some(bid) = be.get("browseId").and_then(|x| x.as_str()) {
            let mut sub_payload = serde_json::json!({
                "browseId": bid,
                "context": ytm_client_ctx()
            });
            if let Some(p) = be.get("params").and_then(|x| x.as_str()) {
                sub_payload["params"] = Value::String(p.to_owned());
            }
            if let Ok(sr) = HTTP_CLIENT
                .post("https://music.youtube.com/youtubei/v1/browse")
                .header("Referer", "https://music.youtube.com/")
                .header("Origin", "https://music.youtube.com")
                .json(&sub_payload)
                .send()
                .await
            {
                if sr.status().is_success() {
                    if let Ok(all_val) = sr.json::<Value>().await {
                        let mut test_songs = Vec::new();
                        collect_objects_by_key(&all_val, "musicResponsiveListItemRenderer", &mut test_songs);
                        if !test_songs.is_empty() {
                            songs_root = all_val;
                        }
                    }
                }
            }
        }
    }

    let mut song_renderers = Vec::new();
    collect_objects_by_key(&songs_root, "musicResponsiveListItemRenderer", &mut song_renderers);
    for item in song_renderers {
        if res.tracks.len() >= 60 {
            break;
        }
        let Some(vid) = find_first_str(item, "videoId") else {
            continue;
        };
        if vid.len() != 11 {
            continue;
        }
        let Some(cols) = item.get("flexColumns").and_then(|c| c.as_array()) else {
            continue;
        };
        let title = cols
            .first()
            .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
            .map(|r| extract_runs_text(&r["text"]))
            .unwrap_or_default();
        if title.trim().is_empty() {
            continue;
        }

        let mut dur_sec = 0;
        let mut fixed = Vec::new();
        collect_objects_by_key(item, "musicResponsiveListItemFixedColumnRenderer", &mut fixed);
        for f in fixed {
            let txt = extract_runs_text(&f["text"]);
            if DUR_ONLY_RE.is_match(txt.trim()) {
                dur_sec = parse_duration_str(&txt);
                break;
            }
        }
        if dur_sec == 0 {
            for col in cols.iter().skip(1) {
                if let Some(r) = col.get("musicResponsiveListItemFlexColumnRenderer") {
                    if let Some(runs) = r.pointer("/text/runs").and_then(|x| x.as_array()) {
                        for run in runs {
                            let t = run.get("text").and_then(|x| x.as_str()).unwrap_or("").trim();
                            if DUR_ONLY_RE.is_match(t) {
                                dur_sec = parse_duration_str(t);
                                break;
                            }
                        }
                    }
                }
                if dur_sec > 0 {
                    break;
                }
            }
        }

        if !res.tracks.iter().any(|x| x.id.eq_ignore_ascii_case(vid)) {
            res.tracks.push(PlaylistItem {
                id: vid.to_owned(),
                title,
                author: res.artist.name.clone(),
                duration_seconds: dur_sec,
            });
        }
    }

    let mut pl_renderers = Vec::new();
    collect_objects_by_key(&root, "musicTwoRowItemRenderer", &mut pl_renderers);
    for item in pl_renderers {
        if res.playlists.len() >= 16 {
            break;
        }
        let pl_id = find_first_str(item, "browseId")
            .or_else(|| find_first_str(item, "playlistId"))
            .unwrap_or("");
        if !(pl_id.starts_with("MPRE")
            || pl_id.starts_with("VL")
            || pl_id.starts_with("PL")
            || pl_id.starts_with("OLAK"))
        {
            continue;
        }
        let pl_title = extract_runs_text(&item["title"]);
        if pl_title.trim().is_empty() {
            continue;
        }
        let sub = extract_runs_text(&item["subtitle"]);
        let thumb_url = extract_best_thumb(item);
        if !res.playlists.iter().any(|x| x.id.eq_ignore_ascii_case(pl_id)) {
            res.playlists.push(PlaylistSearchItem {
                id: pl_id.to_owned(),
                title: pl_title,
                author: res.artist.name.clone(),
                track_count_text: sub,
                thumbnail_url: thumb_url,
            });
        }
    }

    res
}

pub fn get_cached_artist(video_id: &str) -> Option<String> {
    if video_id.trim().is_empty() {
        return None;
    }
    ARTIST_RESOLVE_CACHE
        .lock()
        .get(&video_id.to_ascii_lowercase())
        .cloned()
}

pub fn queue_resolve_artist(video_id: String) {
    if video_id.trim().is_empty() {
        return;
    }
    let key = video_id.to_ascii_lowercase();
    if ARTIST_RESOLVE_CACHE.lock().contains_key(&key) {
        return;
    }
    {
        let mut pend = ARTIST_PENDING.lock();
        if pend.contains(&key) {
            return;
        }
        pend.insert(key.clone());
    }

    RUNTIME.spawn(async move {
        let mut resolved = String::new();
        if let Ok(_permit) = ARTIST_SEM.acquire().await {
            let payload = serde_json::json!({
                "videoId": video_id,
                "context": web_client_ctx()
            });
            if let Ok(resp) = HTTP_CLIENT
                .post("https://www.youtube.com/youtubei/v1/player")
                .json(&payload)
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<Value>().await {
                        if let Some(desc) = val.pointer("/videoDetails/shortDescription").and_then(|x| x.as_str()) {
                            for line in desc.lines().take(25) {
                                let l = line.trim();
                                if l.contains('·') && !l.starts_with("Provided to YouTube") {
                                    if let Some(last) = l.split('·').last() {
                                        let cand = last.trim();
                                        if cand.len() >= 2 && cand.len() <= 60 {
                                            resolved = cand.to_owned();
                                            break;
                                        }
                                    }
                                }
                                if let Some(c) = VOCAL_DESC_RE.captures(l) {
                                    resolved = c[1].trim().to_owned();
                                    break;
                                }
                            }
                        }
                        if resolved.trim().is_empty() {
                            if let Some(auth) = val.pointer("/videoDetails/author").and_then(|x| x.as_str()) {
                                resolved = auth.trim().to_owned();
                            }
                        }
                    }
                }
            }
        }

        ARTIST_PENDING.lock().remove(&key);
        ARTIST_RESOLVE_CACHE.lock().insert(key, resolved.clone());

        if !resolved.trim().is_empty() {
            emit_event(
                "track_artist_resolved",
                &serde_json::json!({ "videoId": video_id, "author": resolved }).to_string(),
            );
        }
    });
}
