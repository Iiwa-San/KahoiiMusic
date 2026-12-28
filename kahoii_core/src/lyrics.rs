use crate::models::{LyricLine, LyricsData};
use crate::{emit_event, paths, storage, RUNTIME};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct TranslationResult {
    pub translation: String,
    pub romaji: String,
    pub source_lang: String,
}

static HTTP_CLIENT: Lazy<reqwest::Client> = Lazy::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .build()
        .expect("lyrics reqwest client")
});

static TRANSLATION_CACHE: Lazy<Mutex<HashMap<String, Option<TranslationResult>>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

static KNOWN_CORRUPTED: &[&str] = &[
    "ちょっと泣いているだけだよ",
    "風抖落雪霜",
    "切り分けた命のひとひら",
];

static LRC_LINE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\[(\d{1,2}):(\d{1,2})(?:\.(\d{1,3}))?\](.*)").unwrap());
static CLEAN_NORM_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"[\s\-_/|–—'"~`\.,!?()\[\]{}【】『』「」・]+"#).unwrap());
static WORD_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\p{L}\p{N}]{2,}").unwrap());
static HASH_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"#(\w+)").unwrap());
static FEAT_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(?:feat\.|ft\.|featuring)\s*([^/|()\[\]–—]+)").unwrap());
static STRIP_HASH_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"#\S+").unwrap());
static STRIP_JP_COV_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(?:弾き語りで)?歌ってみた(?:のさ)?").unwrap());
static STRIP_VER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:covered\s+by|cover|acoustic\s+ver|piano\s+ver|full\s+ver|short\s+ver)\b")
        .unwrap()
});
static STRIP_BRACKET_META_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\s*[\[\({【『「][^\]\)}】』」]*(?:MV|Official|Video|Audio|Lyric|Vietsub|Full|4K|1080p|HD|Sub|Prod|Visualizer|Teaser|Music Video|MusicVideo|OST|Soundtrack|Theme|Clip|wuwa|graduation)[^\]\)}】』」]*[\]\)}】』」]").unwrap()
});
static STRIP_UNBRACKET_META_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:Official\s+(?:Music\s+)?Video|Official\s+Audio|Lyric\s+Video|Music\s+Video|MV|Audio|Official\s+Chinese\s+Lyrics|Official\s+English\s+Lyrics)\b").unwrap()
});
static STRIP_FEAT_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\s*(?:feat\.|ft\.|featuring)\s+[^/| -]+").unwrap());
static STRIP_BRACKETS_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"[\[\](){}【】『』「」"'~]"#).unwrap());
static WHITESPACE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
static TOPIC_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\s*-\s*Topic\b").unwrap());
static ARTIST_NOISE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:Official\s+(?:Channel|Music|Audio|YouTube)|VEVO|Channel)\b").unwrap()
});
static JP_CHAN_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(?:公式チャンネル|Official\s*Channel)").unwrap());
static MPLY_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#""browseId"\s*:\s*"(MPLY[a-zA-Z0-9_\-]+)""#).unwrap());
static PARTICLE_O_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b[Oo]\b").unwrap());
static PAREN_WA_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\(\s*wa\s*\)").unwrap());
static PUNCT_SP_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"([,!?])([^\s])").unwrap());

pub fn contains_cjk(s: &str) -> bool {
    s.chars().any(|c| {
        ('\u{3040}'..='\u{309F}').contains(&c)
            || ('\u{30A0}'..='\u{30FF}').contains(&c)
            || ('\u{4E00}'..='\u{9FFF}').contains(&c)
            || ('\u{3400}'..='\u{4DBF}').contains(&c)
            || ('\u{AC00}'..='\u{D7AF}').contains(&c)
    })
}

pub fn remove_diacritics(text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    let stripped: String = text
        .nfd()
        .filter(|&c| {
            let u = c as u32;
            !((0x0300..=0x036F).contains(&u) || (0x1AB0..=0x1AFF).contains(&u))
        })
        .collect();
    let res: String = stripped.nfc().collect();
    res.replace(['ā', 'ǎ', 'à', 'á', 'Ā', 'Ǎ', 'À', 'Á'], "a")
        .replace(['ō', 'Ō'], "o")
        .replace(['ū', 'Ū'], "u")
        .replace(['ē', 'Ē'], "e")
        .replace(['ī', 'Ī'], "i")
}

pub fn is_corrupted_test_lyrics(content: &str) -> bool {
    !content.trim().is_empty() && KNOWN_CORRUPTED.iter().any(|s| content.contains(s))
}

pub fn purge_disk_cache(video_id: &str) {
    if video_id.trim().is_empty() {
        return;
    }
    for p in [
        paths::saved_lyrics_dir().join(format!("{video_id}.lrc")),
        paths::saved_lyrics_dir().join(format!("{video_id}.txt")),
        paths::saved_lyrics_dir().join(format!("{video_id}_romaji.json")),
        paths::temp_lyrics_dir().join(format!("{video_id}.lrc")),
        paths::temp_lyrics_dir().join(format!("{video_id}.txt")),
        paths::temp_lyrics_dir().join(format!("{video_id}.none")),
        paths::temp_lyrics_dir().join(format!("{video_id}_romaji.json")),
    ] {
        let _ = fs::remove_file(p);
    }
}

pub fn clean_corrupted_test_cache() {
    for dir in [paths::saved_lyrics_dir(), paths::temp_lyrics_dir()] {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
                if ext == "lrc" || ext == "txt" {
                    if let Ok(txt) = fs::read_to_string(&p) {
                        if is_corrupted_test_lyrics(&txt) {
                            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                                purge_disk_cache(stem);
                            }
                        }
                    }
                } else if name.to_ascii_lowercase().ends_with("_romaji.json") {
                    if let Ok(txt) = fs::read_to_string(&p) {
                        if txt.contains("Chotto naite iru dakeda yo")
                            || txt.contains("ちょっと泣いているだけだよ")
                        {
                            let stem = &name[..name.len() - "_romaji.json".len()];
                            purge_disk_cache(stem);
                        }
                    }
                }
            }
        }
    }
}

pub async fn translate_and_romanize(text: &str) -> Option<TranslationResult> {
    let clean = text.trim();
    if clean.is_empty() || !contains_cjk(clean) {
        return None;
    }
    let key = clean.to_ascii_lowercase();
    if let Some(cached) = TRANSLATION_CACHE.lock().get(&key).cloned() {
        return cached;
    }

    let url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl=en&dt=t&dt=rm&q={}",
        urlencoding::encode(clean)
    );
    let mut out: Option<TranslationResult> = None;
    if let Ok(resp) = HTTP_CLIENT.get(&url).send().await {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(parts) = val.as_array().and_then(|a| a.first()).and_then(|x| x.as_array()) {
                    let mut trans = String::new();
                    let mut rom = String::new();
                    for item in parts {
                        if let Some(arr) = item.as_array() {
                            if let Some(t) = arr.first().and_then(|x| x.as_str()) {
                                trans.push_str(t);
                            }
                            if let Some(r) = arr.get(3).and_then(|x| x.as_str()) {
                                if !r.trim().is_empty() {
                                    rom = r.trim().to_owned();
                                }
                            }
                        }
                    }
                    let src_lang = val
                        .as_array()
                        .and_then(|a| a.get(2))
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    let tr = TranslationResult {
                        translation: trans.trim().to_owned(),
                        romaji: rom,
                        source_lang: src_lang,
                    };
                    if !tr.translation.is_empty() || !tr.romaji.is_empty() {
                        out = Some(tr);
                    }
                }
            }
        }
    }
    TRANSLATION_CACHE.lock().insert(key, out.clone());
    out
}

pub fn parse_lrc(content: &str, video_id: &str, title: &str, artist: &str) -> Option<LyricsData> {
    if content.trim().is_empty() {
        return None;
    }
    let mut lines = Vec::new();
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(cap) = LRC_LINE_RE.captures(line) {
            let min = cap[1].parse::<i64>().unwrap_or(0);
            let sec = cap[2].parse::<i64>().unwrap_or(0);
            let ms = cap
                .get(3)
                .map(|m| {
                    let s = m.as_str();
                    if s.len() == 2 {
                        s.parse::<i64>().unwrap_or(0) * 10
                    } else if s.len() == 1 {
                        s.parse::<i64>().unwrap_or(0) * 100
                    } else {
                        s[..s.len().min(3)].parse::<i64>().unwrap_or(0)
                    }
                })
                .unwrap_or(0);
            let ts_ms = (min * 60 + sec) * 1000 + ms;
            lines.push(LyricLine {
                timestamp_ms: ts_ms,
                text: cap[4].trim().to_owned(),
                romanized_text: None,
            });
        }
    }
    if lines.is_empty() {
        return None;
    }
    lines.sort_by_key(|l| l.timestamp_ms);
    Some(LyricsData {
        video_id: video_id.to_owned(),
        title: title.to_owned(),
        artist: artist.to_owned(),
        has_lyrics: true,
        is_synced: true,
        detected_language: None,
        lines,
        plain_text: Some(content.to_owned()),
    })
}

pub fn parse_plain_text(content: &str, video_id: &str, title: &str, artist: &str) -> Option<LyricsData> {
    if content.trim().is_empty() {
        return None;
    }
    let lines: Vec<LyricLine> = content
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(|l| LyricLine {
            timestamp_ms: 0,
            text: l.to_owned(),
            romanized_text: None,
        })
        .collect();
    if lines.is_empty() {
        return None;
    }
    Some(LyricsData {
        video_id: video_id.to_owned(),
        title: title.to_owned(),
        artist: artist.to_owned(),
        has_lyrics: true,
        is_synced: false,
        detected_language: None,
        lines,
        plain_text: Some(content.to_owned()),
    })
}

fn empty_lyrics(video_id: &str) -> LyricsData {
    LyricsData {
        video_id: video_id.to_owned(),
        title: String::new(),
        artist: String::new(),
        has_lyrics: false,
        is_synced: false,
        detected_language: None,
        lines: Vec::new(),
        plain_text: Some(String::new()),
    }
}

pub fn clean_title_for_search(raw: &str) -> String {
    if raw.trim().is_empty() {
        return String::new();
    }
    let s = STRIP_HASH_RE.replace_all(raw, " ");
    let s = STRIP_JP_COV_RE.replace_all(&s, " ");
    let s = STRIP_VER_RE.replace_all(&s, " ");
    let s = STRIP_BRACKET_META_RE.replace_all(&s, " ");
    let s = STRIP_UNBRACKET_META_RE.replace_all(&s, " ");
    let s = STRIP_FEAT_RE.replace_all(&s, " ");
    let s = STRIP_BRACKETS_RE.replace_all(&s, " ");
    let s = WHITESPACE_RE.replace_all(&s, " ");
    s.trim_matches(|c: char| c == ' ' || c == '-' || c == '/' || c == '|' || c == '–' || c == '—' || c == '_' || c == '\t')
        .to_owned()
}

pub fn clean_artist_for_search(raw: &str) -> String {
    if raw.trim().is_empty() {
        return String::new();
    }
    let s = TOPIC_RE.replace_all(raw, " ");
    let s = ARTIST_NOISE_RE.replace_all(&s, " ");
    let s = JP_CHAN_RE.replace_all(&s, " ");
    let s = STRIP_BRACKETS_RE.replace_all(&s, " ");
    let s = WHITESPACE_RE.replace_all(&s, " ");
    s.trim_matches(|c: char| c == ' ' || c == '-' || c == '/' || c == '|' || c == '–' || c == '—' || c == '_' || c == '\t')
        .to_owned()
}

fn normalize_for_match(s: &str) -> String {
    if s.trim().is_empty() {
        return String::new();
    }
    CLEAN_NORM_RE.replace_all(&s.to_lowercase(), "").into_owned()
}

fn is_stop_word(w: &str) -> bool {
    matches!(
        w,
        "the" | "a" | "an" | "and" | "or" | "in" | "on" | "at" | "to" | "for" | "of" | "with" | "by"
            | "from" | "is" | "it" | "no" | "ga" | "wa" | "wo" | "ni" | "de" | "va" | "la"
    )
}

async fn are_artists_similar(a1: &str, a2: &str, allow_trans: bool) -> bool {
    if a1.trim().is_empty() || a2.trim().is_empty() {
        return true;
    }
    let n1 = normalize_for_match(a1);
    let n2 = normalize_for_match(a2);
    if n1 == n2 || n1.contains(&n2) || n2.contains(&n1) {
        return true;
    }

    if allow_trans {
        if contains_cjk(a1) {
            if let Some(t1) = translate_and_romanize(a1).await {
                if !t1.translation.is_empty()
                    && !t1.translation.eq_ignore_ascii_case(a1)
                    && Box::pin(are_artists_similar(&t1.translation, a2, false)).await
                {
                    return true;
                }
                let rom = remove_diacritics(&t1.romaji);
                if !rom.is_empty()
                    && !rom.eq_ignore_ascii_case(a1)
                    && Box::pin(are_artists_similar(&rom, a2, false)).await
                {
                    return true;
                }
            }
        }
        if contains_cjk(a2) {
            if let Some(t2) = translate_and_romanize(a2).await {
                if !t2.translation.is_empty()
                    && !t2.translation.eq_ignore_ascii_case(a2)
                    && Box::pin(are_artists_similar(a1, &t2.translation, false)).await
                {
                    return true;
                }
                let rom = remove_diacritics(&t2.romaji);
                if !rom.is_empty()
                    && !rom.eq_ignore_ascii_case(a2)
                    && Box::pin(are_artists_similar(a1, &rom, false)).await
                {
                    return true;
                }
            }
        }
    }

    let low2 = a2.to_lowercase();
    let w2: HashSet<&str> = WORD_RE.find_iter(&low2).map(|m| m.as_str()).collect();
    let low1 = a1.to_lowercase();
    for m in WORD_RE.find_iter(&low1) {
        if w2.contains(m.as_str()) {
            return true;
        }
    }
    false
}

async fn is_title_match(
    target_title: &str,
    result_track: &str,
    target_artist: &str,
    result_artist: &str,
    result_album: &str,
    allow_trans: bool,
) -> bool {
    if target_title.trim().is_empty() || result_track.trim().is_empty() {
        return false;
    }
    let a_target = normalize_for_match(target_artist);
    let a_result = normalize_for_match(result_artist);
    if !a_target.is_empty()
        && !a_result.is_empty()
        && !are_artists_similar(&a_target, &a_result, false).await
    {
        return false;
    }

    let t_target = normalize_for_match(target_title);
    let t_track = normalize_for_match(result_track);
    if t_target == t_track {
        return true;
    }
    let c_target = normalize_for_match(&clean_title_for_search(target_title));
    let c_track = normalize_for_match(&clean_title_for_search(result_track));
    if !c_target.is_empty() && c_target == c_track {
        return true;
    }

    if allow_trans && contains_cjk(target_title) {
        if let Some(tr) = translate_and_romanize(target_title).await {
            if !tr.translation.is_empty()
                && !tr.translation.eq_ignore_ascii_case(target_title)
                && Box::pin(is_title_match(
                    &tr.translation,
                    result_track,
                    target_artist,
                    result_artist,
                    result_album,
                    false,
                ))
                .await
            {
                return true;
            }
            let rom = remove_diacritics(&tr.romaji);
            if !rom.is_empty()
                && !rom.eq_ignore_ascii_case(target_title)
                && Box::pin(is_title_match(
                    &rom,
                    result_track,
                    target_artist,
                    result_artist,
                    result_album,
                    false,
                ))
                .await
            {
                return true;
            }
        }
    }

    if t_target.chars().count() >= 4
        && t_track.chars().count() >= 4
        && (t_target.contains(&t_track) || t_track.contains(&t_target))
    {
        let len1 = t_target.chars().count();
        let len2 = t_track.chars().count();
        if (len1.min(len2) as f64) / (len1.max(len2) as f64) >= 0.50 {
            return true;
        }
    }

    let t_album = normalize_for_match(result_album);
    if !t_album.is_empty()
        && (t_target == t_album || (t_target.chars().count() >= 4 && t_album.contains(&t_target)))
        && (a_target.is_empty()
            || a_result.is_empty()
            || are_artists_similar(&a_target, &a_result, false).await)
    {
        return true;
    }

    let low1 = target_title.to_lowercase();
    let low2 = result_track.to_lowercase();
    let w1: Vec<&str> = WORD_RE
        .find_iter(&low1)
        .map(|m| m.as_str())
        .filter(|w| !is_stop_word(w))
        .collect();
    let w2: HashSet<&str> = WORD_RE
        .find_iter(&low2)
        .map(|m| m.as_str())
        .filter(|w| !is_stop_word(w))
        .collect();
    if !w1.is_empty() && !w2.is_empty() {
        let matched = w1.iter().filter(|w| w2.contains(**w)).count();
        if (matched as f64) / (w1.len().min(w2.len()) as f64) >= 0.55 {
            return true;
        }
    }

    false
}

#[derive(Debug, Clone)]
struct SearchCandidate {
    track: String,
    artist: String,
}

async fn build_search_candidates(title: &str, artist: &str) -> Vec<SearchCandidate> {
    let mut list: Vec<SearchCandidate> = Vec::new();
    let clean_t = clean_title_for_search(title);
    let mut clean_a = clean_artist_for_search(artist);

    if clean_a.is_empty() {
        if let Some(c) = HASH_RE.captures(title) {
            clean_a = clean_artist_for_search(c[1].trim());
        }
    }

    // 「Track」 / 『Track』 / 【Track】 patterns
    static JP_SLASH_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"^[\u{300C}\u{300E}\u{3010}]([^/\u{300D}\u{300F}\u{3011}]+)/([^/\u{300D}\u{300F}\u{3011}]+)[\u{300D}\u{300F}\u{3011}]").unwrap());
    static JP_ART_TRK_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"([^\s\u{300C}\u{300E}\u{3010}]+)\s*[\u{300C}\u{300E}\u{3010}]([^\u{300D}\u{300F}\u{3011}]+)[\u{300D}\u{300F}\u{3011}]").unwrap());
    static JP_TRACK_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"[\u{300C}\u{300E}\u{3010}]([^\u{300D}\u{300F}\u{3011}]+)[\u{300D}\u{300F}\u{3011}]").unwrap());

    if let Some(c) = JP_SLASH_RE.captures(title) {
        list.push(SearchCandidate {
            track: c[1].trim().into(),
            artist: c[2].trim().into(),
        });
        list.push(SearchCandidate {
            track: c[2].trim().into(),
            artist: c[1].trim().into(),
        });
    }
    if let Some(c) = JP_ART_TRK_RE.captures(title) {
        list.push(SearchCandidate {
            track: c[2].trim().into(),
            artist: c[1].trim().into(),
        });
        list.push(SearchCandidate {
            track: c[1].trim().into(),
            artist: c[2].trim().into(),
        });
    }
    if let Some(c) = JP_TRACK_RE.captures(title) {
        let inner = c[1].trim();
        if !inner.is_empty() {
            if let Some((a, b)) = inner.split_once('/') {
                list.push(SearchCandidate {
                    track: a.trim().into(),
                    artist: b.trim().into(),
                });
                list.push(SearchCandidate {
                    track: b.trim().into(),
                    artist: a.trim().into(),
                });
            } else {
                list.insert(
                    0,
                    SearchCandidate {
                        track: inner.into(),
                        artist: clean_a.clone(),
                    },
                );
            }
        }
    }

    for sep in [" | ", " - ", " / ", " – ", " — "] {
        if clean_t.contains(sep) {
            let parts: Vec<&str> = clean_t.split(sep).filter(|s| !s.trim().is_empty()).collect();
            if parts.len() >= 2 {
                let p0 = parts[0].trim();
                let p1 = parts[1].trim();
                if !clean_a.is_empty() && are_artists_similar(p0, &clean_a, true).await {
                    list.insert(0, SearchCandidate { track: p1.into(), artist: clean_a.clone() });
                    list.insert(1, SearchCandidate { track: p1.into(), artist: p0.into() });
                } else if !clean_a.is_empty() && are_artists_similar(p1, &clean_a, true).await {
                    list.insert(0, SearchCandidate { track: p0.into(), artist: clean_a.clone() });
                    list.insert(1, SearchCandidate { track: p0.into(), artist: p1.into() });
                } else {
                    list.push(SearchCandidate { track: p0.into(), artist: p1.into() });
                    list.push(SearchCandidate { track: p1.into(), artist: p0.into() });
                    if !clean_a.is_empty() {
                        list.push(SearchCandidate { track: p0.into(), artist: clean_a.clone() });
                        list.push(SearchCandidate { track: p1.into(), artist: clean_a.clone() });
                    }
                }
            }
            break;
        }
    }

    if let Some(c) = FEAT_RE.captures(title) {
        let feat = c[1].trim();
        if !feat.is_empty() {
            let base_t = if !clean_t.is_empty() { clean_t.as_str() } else { title };
            if !clean_a.is_empty() {
                list.push(SearchCandidate {
                    track: base_t.into(),
                    artist: format!("{clean_a} feat. {feat}"),
                });
                list.push(SearchCandidate {
                    track: base_t.into(),
                    artist: format!("{clean_a} & {feat}"),
                });
            }
            list.push(SearchCandidate {
                track: base_t.into(),
                artist: feat.into(),
            });
        }
    }

    if !clean_t.is_empty() {
        if !clean_a.is_empty() {
            if let Some(pos) = clean_t.to_lowercase().find(&clean_a.to_lowercase()) {
                let mut without = String::with_capacity(clean_t.len());
                without.push_str(&clean_t[..pos]);
                without.push_str(&clean_t[pos + clean_a.len()..]);
                let trimmed = without
                    .trim_matches(|c: char| " -/|–—_".contains(c))
                    .trim()
                    .to_owned();
                list.insert(
                    0,
                    SearchCandidate {
                        track: if !trimmed.is_empty() { trimmed } else { clean_t.clone() },
                        artist: clean_a.clone(),
                    },
                );
            } else {
                list.insert(
                    0,
                    SearchCandidate {
                        track: clean_t.clone(),
                        artist: clean_a.clone(),
                    },
                );
            }
        }
        list.push(SearchCandidate {
            track: clean_t,
            artist: String::new(),
        });
    }

    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for pass in [true, false] {
        for c in &list {
            let t = WHITESPACE_RE.replace_all(&c.track, " ").trim().to_owned();
            let a = WHITESPACE_RE.replace_all(&c.artist, " ").trim().to_owned();
            if t.is_empty() || (pass && a.is_empty()) {
                continue;
            }
            let key = format!("{}||{}", t.to_lowercase(), a.to_lowercase());
            if seen.insert(key) {
                unique.push(SearchCandidate { track: t, artist: a });
            }
        }
    }
    unique
}

async fn try_fetch_from_lrclib(
    video_id: &str,
    title: &str,
    artist: &str,
    duration_seconds: i32,
) -> Option<LyricsData> {
    let raw = build_search_candidates(title, artist).await;
    if raw.is_empty() {
        return None;
    }

    let mut candidates = Vec::new();
    candidates.push(raw[0].clone());
    let clean_a = clean_artist_for_search(artist);

    let cjk_tracks: Vec<String> = raw
        .iter()
        .map(|c| c.track.clone())
        .filter(|t| contains_cjk(t))
        .take(2)
        .collect();
    for trk in cjk_tracks {
        if let Some(res) = translate_and_romanize(&trk).await {
            let clean_rom = remove_diacritics(&res.romaji);
            if !res.translation.is_empty() && !res.translation.eq_ignore_ascii_case(&trk) {
                candidates.push(SearchCandidate {
                    track: res.translation.clone(),
                    artist: clean_a.clone(),
                });
            }
            if !clean_rom.is_empty() && !clean_rom.eq_ignore_ascii_case(&trk) {
                candidates.push(SearchCandidate {
                    track: clean_rom,
                    artist: clean_a.clone(),
                });
            }
        }
    }

    if contains_cjk(&clean_a) {
        if let Some(ar) = translate_and_romanize(&clean_a).await {
            if !ar.translation.is_empty() && !ar.translation.eq_ignore_ascii_case(&clean_a) {
                let snapshot = candidates.clone();
                for c in snapshot {
                    candidates.push(SearchCandidate {
                        track: c.track,
                        artist: ar.translation.clone(),
                    });
                }
            }
        }
    }

    for rc in raw {
        if !candidates
            .iter()
            .any(|c| c.track.eq_ignore_ascii_case(&rc.track) && c.artist.eq_ignore_ascii_case(&rc.artist))
        {
            candidates.push(rc);
        }
    }

    let mut best_synced: Option<Value> = None;
    let mut best_plain: Option<Value> = None;

    for cand in candidates.into_iter().take(8) {
        if duration_seconds > 0 && !cand.artist.trim().is_empty() {
            let url = format!(
                "https://lrclib.net/api/get?track_name={}&artist_name={}&duration={}",
                urlencoding::encode(&cand.track),
                urlencoding::encode(&cand.artist),
                duration_seconds
            );
            if let Ok(resp) = HTTP_CLIENT
                .get(&url)
                .header("User-Agent", "KahoiiMusic/2.0 (https://github.com/kahoii/music)")
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(item) = resp.json::<Value>().await {
                        if !item["instrumental"].as_bool().unwrap_or(false) {
                            if let Some(synced) = item["syncedLyrics"].as_str().filter(|s| !s.trim().is_empty()) {
                                if let Some(d) = parse_lrc(synced, video_id, title, artist) {
                                    return Some(d);
                                }
                            } else if item["plainLyrics"].as_str().map(|s| !s.trim().is_empty()).unwrap_or(false)
                                && best_plain.is_none()
                            {
                                best_plain = Some(item);
                            }
                        }
                    }
                }
            }
        }

        let urls = [
            if !cand.artist.trim().is_empty() {
                format!(
                    "https://lrclib.net/api/search?track_name={}&artist_name={}",
                    urlencoding::encode(&cand.track),
                    urlencoding::encode(&cand.artist)
                )
            } else {
                format!(
                    "https://lrclib.net/api/search?track_name={}",
                    urlencoding::encode(&cand.track)
                )
            },
            format!(
                "https://lrclib.net/api/search?q={}",
                urlencoding::encode(format!("{} {}", cand.track, cand.artist).trim())
            ),
        ];

        for u in urls {
            let Ok(resp) = HTTP_CLIENT
                .get(&u)
                .header("User-Agent", "KahoiiMusic/2.0 (https://github.com/kahoii/music)")
                .send()
                .await
            else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Ok(list) = resp.json::<Vec<Value>>().await else {
                continue;
            };
            for item in list {
                if item["instrumental"].as_bool().unwrap_or(false) {
                    continue;
                }
                let synced = item["syncedLyrics"].as_str().unwrap_or("");
                let plain = item["plainLyrics"].as_str().unwrap_or("");
                if synced.trim().is_empty() && plain.trim().is_empty() {
                    continue;
                }
                let item_track = item["trackName"].as_str().unwrap_or("");
                let item_artist = item["artistName"].as_str().unwrap_or("");
                let item_album = item["albumName"].as_str().unwrap_or("");
                let eff_art = if !artist.trim().is_empty() {
                    artist
                } else {
                    &cand.artist
                };
                if !is_title_match(&cand.track, item_track, eff_art, item_artist, item_album, true).await {
                    continue;
                }
                let item_dur = item["duration"].as_f64().unwrap_or(0.0).round() as i32;
                if duration_seconds > 0 && item_dur > 0 && (item_dur - duration_seconds).abs() > 28 {
                    continue;
                }
                if !synced.trim().is_empty() {
                    if duration_seconds <= 0 || item_dur <= 0 || (item_dur - duration_seconds).abs() <= 8 {
                        if let Some(d) = parse_lrc(synced, video_id, title, artist) {
                            return Some(d);
                        }
                    }
                    let replace = match &best_synced {
                        None => true,
                        Some(prev) => {
                            let prev_dur = prev["duration"].as_f64().unwrap_or(0.0).round() as i32;
                            duration_seconds > 0 && (item_dur - duration_seconds).abs() < (prev_dur - duration_seconds).abs()
                        }
                    };
                    if replace {
                        best_synced = Some(item);
                    }
                } else if best_plain.is_none() {
                    best_plain = Some(item);
                }
            }
        }
    }

    if let Some(best) = best_synced {
        if let Some(synced) = best["syncedLyrics"].as_str() {
            if let Some(d) = parse_lrc(synced, video_id, title, artist) {
                return Some(d);
            }
        }
    }
    if let Some(best) = best_plain {
        if let Some(plain) = best["plainLyrics"].as_str() {
            return parse_plain_text(plain, video_id, title, artist);
        }
    }
    None
}

async fn try_fetch_from_youtube_music(video_id: &str, title: &str, artist: &str) -> Option<LyricsData> {
    let payload_next = serde_json::json!({
        "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": "1.20230515.01.00", "hl": "vi", "gl": "VN" } },
        "videoId": video_id
    });
    let resp_next = HTTP_CLIENT
        .post("https://music.youtube.com/youtubei/v1/next")
        .header("Origin", "https://music.youtube.com")
        .header("Referer", format!("https://music.youtube.com/watch?v={video_id}"))
        .json(&payload_next)
        .send()
        .await
        .ok()?;
    if !resp_next.status().is_success() {
        return None;
    }
    let json_next = resp_next.text().await.ok()?;
    let browse_id = MPLY_RE.captures(&json_next).map(|c| c[1].to_owned())?;

    let payload_browse = serde_json::json!({
        "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": "1.20230515.01.00", "hl": "vi", "gl": "VN" } },
        "browseId": browse_id
    });
    let resp_browse = HTTP_CLIENT
        .post("https://music.youtube.com/youtubei/v1/browse")
        .header("Origin", "https://music.youtube.com")
        .header("Referer", format!("https://music.youtube.com/watch?v={video_id}"))
        .json(&payload_browse)
        .send()
        .await
        .ok()?;
    if !resp_browse.status().is_success() {
        return None;
    }
    let val = resp_browse.json::<Value>().await.ok()?;
    let runs = val
        .pointer("/contents/sectionListRenderer/contents/0/musicDescriptionShelfRenderer/description/runs")
        .or_else(|| val.pointer("/contents/sectionListRenderer/contents/0/musicDescriptionShelfRenderer/runs"))
        .and_then(|r| r.as_array())?;
    let mut text = String::new();
    for r in runs {
        if let Some(t) = r.get("text").and_then(|x| x.as_str()) {
            text.push_str(t);
        }
    }
    parse_plain_text(text.trim(), video_id, title, artist)
}

fn format_anime_romaji(text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    let s = text
        .replace('ō', "ou")
        .replace('Ō', "Ou")
        .replace('ū', "uu")
        .replace('Ū', "Uu")
        .replace('ā', "aa")
        .replace('Ā', "Aa")
        .replace('ī', "ii")
        .replace('Ī', "Ii")
        .replace('ē', "ee")
        .replace('Ē', "Ee");
    let s = PARTICLE_O_RE.replace_all(&s, "wo");
    let s = PAREN_WA_RE.replace_all(&s, "(Wa)");
    let s = PUNCT_SP_RE.replace_all(&s, "$1 $2");
    let s = WHITESPACE_RE.replace_all(&s, " ").trim().to_owned();
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => s,
    }
}

fn format_chinese_pinyin(text: &str) -> String {
    let s = WHITESPACE_RE.replace_all(text, " ").trim().to_owned();
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => s,
    }
}

fn detect_lang(lines: &[LyricLine]) -> Option<&'static str> {
    let mut kana = 0;
    let mut hanzi = 0;
    for l in lines {
        for c in l.text.chars() {
            if ('\u{3040}'..='\u{30FF}').contains(&c) {
                kana += 1;
            } else if ('\u{4E00}'..='\u{9FFF}').contains(&c) {
                hanzi += 1;
            }
        }
    }
    if kana >= 2 {
        Some("ja")
    } else if hanzi >= 4 {
        Some("zh-CN")
    } else {
        None
    }
}

fn attach_cached_romanization(data: &mut LyricsData, video_id: &str) -> bool {
    if video_id.trim().is_empty() || data.lines.is_empty() {
        return false;
    }
    if let Some(l) = detect_lang(&data.lines) {
        data.detected_language = Some(if l == "ja" { "ja".into() } else { "zh".into() });
    }
    let saved_rom = paths::saved_lyrics_dir().join(format!("{video_id}_romaji.json"));
    let temp_rom = paths::temp_lyrics_dir().join(format!("{video_id}_romaji.json"));
    let file = if saved_rom.exists() {
        Some(saved_rom)
    } else if temp_rom.exists() {
        Some(temp_rom)
    } else {
        None
    };
    if let Some(p) = file {
        if let Ok(json) = fs::read_to_string(p) {
            if let Ok(list) = serde_json::from_str::<Vec<String>>(&json) {
                if list.len() == data.lines.len() {
                    for (line, rom) in data.lines.iter_mut().zip(list.into_iter()) {
                        line.romanized_text = Some(rom);
                    }
                    return data.lines.iter().any(|l| {
                        l.romanized_text
                            .as_ref()
                            .map(|r| !r.is_empty())
                            .unwrap_or(false)
                    });
                }
            }
        }
    }
    false
}

fn trigger_background_romanization(video_id: String, mut data: LyricsData) {
    if !data.has_lyrics || data.lines.is_empty() {
        return;
    }
    RUNTIME.spawn(async move {
        if attach_cached_romanization(&mut data, &video_id) {
            return;
        }
        let Some(lang) = detect_lang(&data.lines) else {
            return;
        };
        data.detected_language = Some(if lang == "ja" { "ja".into() } else { "zh".into() });

        let batch_size = 25;
        let total = data.lines.len();
        for start in (0..total).step_by(batch_size) {
            let end = (start + batch_size).min(total);
            let batch_lines: Vec<&str> = data.lines[start..end]
                .iter()
                .map(|l| {
                    let t = l.text.trim();
                    if t.is_empty() { "♪" } else { t }
                })
                .collect();
            let batch_text = batch_lines.join(" ~ ");
            let url = format!(
                "https://translate.googleapis.com/translate_a/single?client=dict-chrome-ex&sl={lang}&tl=en&dt=rm&q={}",
                urlencoding::encode(&batch_text)
            );
            if let Ok(resp) = HTTP_CLIENT.get(&url).send().await {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<Value>().await {
                        if let Some(rom_str) = val.pointer("/0/0/3").and_then(|x| x.as_str()) {
                            for (i, part) in rom_str.split('~').enumerate() {
                                if start + i < end {
                                    let r = part.trim();
                                    if r != "♪" {
                                        let formatted = if lang == "ja" {
                                            format_anime_romaji(r)
                                        } else {
                                            format_chinese_pinyin(r)
                                        };
                                        data.lines[start + i].romanized_text = Some(formatted);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let has_rom = data.lines.iter().any(|l| {
            l.romanized_text
                .as_ref()
                .map(|r| !r.is_empty())
                .unwrap_or(false)
        });
        if !video_id.is_empty() && has_rom {
            let rom_list: Vec<String> = data
                .lines
                .iter()
                .map(|l| l.romanized_text.clone().unwrap_or_default())
                .collect();
            if let Ok(json) = serde_json::to_string(&rom_list) {
                paths::ensure_directories_exist();
                let _ = fs::write(
                    paths::temp_lyrics_dir().join(format!("{video_id}_romaji.json")),
                    &json,
                );
                if storage::saved_is_track_saved(&video_id) {
                    let _ = fs::write(
                        paths::saved_lyrics_dir().join(format!("{video_id}_romaji.json")),
                        &json,
                    );
                }
            }
            emit_event(
                "lyrics_updated",
                &serde_json::json!({ "videoId": video_id, "lyrics": data }).to_string(),
            );
        }
    });
}

fn cache_lyrics(video_id: &str, data: &LyricsData) {
    if video_id.trim().is_empty() || !data.has_lyrics {
        return;
    }
    paths::ensure_directories_exist();
    let text = data.plain_text.as_deref().unwrap_or("");
    if data.is_synced {
        let _ = fs::write(paths::temp_lyrics_dir().join(format!("{video_id}.lrc")), text);
        if storage::saved_is_track_saved(video_id) {
            let _ = fs::write(paths::saved_lyrics_dir().join(format!("{video_id}.lrc")), text);
        }
    }
    let _ = fs::write(paths::temp_lyrics_dir().join(format!("{video_id}.txt")), text);
    if storage::saved_is_track_saved(video_id) {
        let _ = fs::write(paths::saved_lyrics_dir().join(format!("{video_id}.txt")), text);
    }
}

fn try_read_cached_file(path: &PathBuf, is_lrc: bool, video_id: &str, title: &str, artist: &str, dur: i32) -> Option<LyricsData> {
    let content = fs::read_to_string(path).ok()?;
    if is_corrupted_test_lyrics(&content) {
        purge_disk_cache(video_id);
        return None;
    }
    let mut data = if is_lrc {
        parse_lrc(&content, video_id, title, artist)?
    } else {
        parse_plain_text(&content, video_id, title, artist)?
    };
    if is_lrc && dur > 0 {
        let max_sec = data.lines.last().map(|l| l.timestamp_ms / 1000).unwrap_or(0) as i32;
        if max_sec > dur + 12 {
            purge_disk_cache(video_id);
            return None;
        }
    }
    if !attach_cached_romanization(&mut data, video_id) {
        trigger_background_romanization(video_id.to_owned(), data.clone());
    }
    Some(data)
}

pub async fn fetch_lyrics(
    video_id: &str,
    title: &str,
    artist: &str,
    duration_seconds: i32,
    force_refresh: bool,
) -> LyricsData {
    let vid = video_id.trim();
    let ttl = title.trim();
    let art = artist.trim();
    if vid.is_empty() && ttl.is_empty() {
        return empty_lyrics(vid);
    }
    paths::ensure_directories_exist();

    if force_refresh && !vid.is_empty() {
        purge_disk_cache(vid);
    }

    if !vid.is_empty() {
        if let Some(d) = try_read_cached_file(
            &paths::saved_lyrics_dir().join(format!("{vid}.lrc")),
            true,
            vid,
            ttl,
            art,
            duration_seconds,
        ) {
            return d;
        }
        let none_path = paths::temp_lyrics_dir().join(format!("{vid}.none"));
        if !force_refresh && none_path.exists() {
            if let Ok(meta) = fs::metadata(&none_path) {
                if let Ok(mod_t) = meta.modified() {
                    if SystemTime::now()
                        .duration_since(mod_t)
                        .map(|d| d.as_secs() < 1800)
                        .unwrap_or(true)
                    {
                        return empty_lyrics(vid);
                    }
                }
            }
        }
        if let Some(d) = try_read_cached_file(
            &paths::temp_lyrics_dir().join(format!("{vid}.lrc")),
            true,
            vid,
            ttl,
            art,
            duration_seconds,
        ) {
            return d;
        }
    }

    let lrclib_res = try_fetch_from_lrclib(vid, ttl, art, duration_seconds).await;
    if let Some(ref d) = lrclib_res {
        if d.has_lyrics && d.is_synced {
            cache_lyrics(vid, d);
            trigger_background_romanization(vid.to_owned(), d.clone());
            return d.clone();
        }
    }

    if !vid.is_empty() {
        for p in [
            paths::saved_lyrics_dir().join(format!("{vid}.txt")),
            paths::temp_lyrics_dir().join(format!("{vid}.txt")),
        ] {
            if let Some(d) = try_read_cached_file(&p, false, vid, ttl, art, duration_seconds) {
                return d;
            }
        }
    }

    if let Some(d) = lrclib_res {
        if d.has_lyrics {
            cache_lyrics(vid, &d);
            trigger_background_romanization(vid.to_owned(), d.clone());
            return d;
        }
    }

    if vid.len() == 11 {
        if let Some(d) = try_fetch_from_youtube_music(vid, ttl, art).await {
            if d.has_lyrics {
                cache_lyrics(vid, &d);
                trigger_background_romanization(vid.to_owned(), d.clone());
                return d;
            }
        }
    }

    if !ttl.is_empty() {
        let mut q = clean_title_for_search(ttl);
        if !art.is_empty() && !q.to_lowercase().contains(&art.to_lowercase()) {
            q = format!("{q} {art}");
        }
        let songs = crate::youtube::search_songs_ytm(&q, 1).await;
        if let Some(official) = songs.first() {
            if !official.id.eq_ignore_ascii_case(vid) {
                if let Some(d) = try_fetch_from_lrclib(vid, ttl, art, 0).await {
                    if d.has_lyrics && d.is_synced {
                        cache_lyrics(vid, &d);
                        trigger_background_romanization(vid.to_owned(), d.clone());
                        return d;
                    }
                }
                if let Some(mut d) = try_fetch_from_youtube_music(&official.id, ttl, art).await {
                    if d.has_lyrics {
                        d.video_id = vid.to_owned();
                        cache_lyrics(vid, &d);
                        trigger_background_romanization(vid.to_owned(), d.clone());
                        return d;
                    }
                }
            }
        }
    }

    if !vid.is_empty() {
        let _ = fs::write(
            paths::temp_lyrics_dir().join(format!("{vid}.none")),
            chrono::Utc::now().to_rfc3339(),
        );
    }

    empty_lyrics(vid)
}

pub fn prefetch_lyrics(video_id: String, title: String, artist: String, duration_seconds: i32) {
    if video_id.trim().is_empty() {
        return;
    }
    RUNTIME.spawn(async move {
        let cached = [
            paths::saved_lyrics_dir().join(format!("{video_id}.lrc")),
            paths::temp_lyrics_dir().join(format!("{video_id}.lrc")),
            paths::saved_lyrics_dir().join(format!("{video_id}.txt")),
            paths::temp_lyrics_dir().join(format!("{video_id}.txt")),
        ]
        .iter()
        .any(|p| p.exists());
        if !cached {
            let _ = fetch_lyrics(&video_id, &title, &artist, duration_seconds, false).await;
        }
    });
}
