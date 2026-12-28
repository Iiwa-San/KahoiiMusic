use once_cell::sync::OnceCell;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AppPathsInfo {
    pub is_dev: bool,
    pub base_directory: String,
    pub data_root: String,
    pub saved_dir: String,
    pub saved_audio_dir: String,
    pub saved_thumb_dir: String,
    pub saved_lyrics_dir: String,
    pub saved_json_file: String,
    pub playlists_json_file: String,
    pub favorites_json_file: String,
    pub temp_dir: String,
    pub temp_audio_dir: String,
    pub temp_thumb_dir: String,
    pub temp_lyrics_dir: String,
}

static OVERRIDE_IS_DEV: RwLock<Option<bool>> = RwLock::new(None);
static BASE_DIR_ONCE: OnceCell<PathBuf> = OnceCell::new();
static DATA_ROOT_ONCE: RwLock<Option<PathBuf>> = RwLock::new(None);

pub fn init_environment(base_dir: Option<&str>, is_dev_hint: Option<bool>) {
    if let Some(dir) = base_dir {
        if !dir.trim().is_empty() {
            let _ = BASE_DIR_ONCE.set(PathBuf::from(dir.trim()));
        }
    }
    if let Some(dev) = is_dev_hint {
        *OVERRIDE_IS_DEV.write() = Some(dev);
    }
    *DATA_ROOT_ONCE.write() = None;
    ensure_directories_exist();
}

pub fn base_directory() -> PathBuf {
    BASE_DIR_ONCE
        .get_or_init(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
        })
        .clone()
}

pub fn is_dev() -> bool {
    if let Some(v) = *OVERRIDE_IS_DEV.read() {
        return v;
    }
    let base = base_directory();
    let base_str = base.to_string_lossy().to_ascii_lowercase();
    if base_str.contains("\\bin\\debug") || base_str.contains("\\bin\\release") {
        return true;
    }
    let mut cur = Some(base.as_path());
    for _ in 0..4 {
        if let Some(p) = cur {
            if p.join("KahoiiMusic.csproj").exists()
                || p.join("KahoiiMusic.sln").exists()
                || p.join(".git").exists()
            {
                return true;
            }
            cur = p.parent();
        } else {
            break;
        }
    }
    false
}

fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(base_directory)
}

pub fn roaming_app_data() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(local_app_data)
}

fn normalize_path_cmp(p: &Path) -> String {
    p.to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase()
}

pub fn data_root() -> PathBuf {
    if let Some(cached) = DATA_ROOT_ONCE.read().clone() {
        return cached;
    }
    let root = compute_data_root();
    *DATA_ROOT_ONCE.write() = Some(root.clone());
    root
}

fn compute_data_root() -> PathBuf {
    if is_dev() {
        return local_app_data().join("KahoiiMusic_Dev");
    }

    let base = base_directory();
    let base_norm = normalize_path_cmp(&base);

    let is_desktop = std::env::var_os("USERPROFILE")
        .map(|u| normalize_path_cmp(&PathBuf::from(u).join("Desktop")) == base_norm)
        .unwrap_or(false)
        || std::env::var_os("PUBLIC")
            .map(|p| normalize_path_cmp(&PathBuf::from(p).join("Desktop")) == base_norm)
            .unwrap_or(false);

    let is_program_files = std::env::var_os("ProgramFiles")
        .map(|pf| {
            let n = normalize_path_cmp(&PathBuf::from(pf));
            !n.is_empty() && base_norm.starts_with(&n)
        })
        .unwrap_or(false)
        || std::env::var_os("ProgramFiles(x86)")
            .map(|pf| {
                let n = normalize_path_cmp(&PathBuf::from(pf));
                !n.is_empty() && base_norm.starts_with(&n)
            })
            .unwrap_or(false);

    if is_desktop || is_program_files {
        local_app_data().join("KahoiiMusic")
    } else {
        base
    }
}

pub fn saved_dir() -> PathBuf {
    data_root().join("Saved")
}
pub fn saved_audio_dir() -> PathBuf {
    saved_dir().join("audio")
}
pub fn saved_thumb_dir() -> PathBuf {
    saved_dir().join("thumb")
}
pub fn saved_lyrics_dir() -> PathBuf {
    saved_dir().join("lyrics")
}
pub fn saved_json_file() -> PathBuf {
    saved_dir().join("saved.json")
}
pub fn playlists_json_file() -> PathBuf {
    saved_dir().join("playlists.json")
}
pub fn favorites_json_file() -> PathBuf {
    saved_dir().join("favorites.json")
}
pub fn history_json_file() -> PathBuf {
    saved_dir().join("history.json")
}
pub fn deleted_history_json_file() -> PathBuf {
    saved_dir().join("deleted_history.json")
}
pub fn settings_json_file() -> PathBuf {
    saved_dir().join("settings.json")
}
pub fn audio_effects_json_file() -> PathBuf {
    saved_dir().join("audio_effects.json")
}
pub fn ytm_auth_json_file() -> PathBuf {
    saved_dir().join("ytm_auth.json")
}
pub fn session_json_file() -> PathBuf {
    saved_dir().join("user_session.json")
}
pub fn avatar_png_file() -> PathBuf {
    saved_dir().join("avatar.png")
}

pub fn temp_dir() -> PathBuf {
    data_root().join("KahoiiTemp")
}
pub fn temp_audio_dir() -> PathBuf {
    temp_dir().join("audio")
}
pub fn temp_thumb_dir() -> PathBuf {
    temp_dir().join("thumb")
}
pub fn temp_lyrics_dir() -> PathBuf {
    temp_dir().join("lyrics")
}

pub fn ensure_directories_exist() {
    let dirs = [
        data_root(),
        saved_dir(),
        saved_audio_dir(),
        saved_thumb_dir(),
        saved_lyrics_dir(),
        temp_dir(),
        temp_audio_dir(),
        temp_thumb_dir(),
        temp_lyrics_dir(),
    ];
    for d in dirs {
        let _ = std::fs::create_dir_all(d);
    }
}

pub fn get_paths_info() -> AppPathsInfo {
    AppPathsInfo {
        is_dev: is_dev(),
        base_directory: base_directory().to_string_lossy().into_owned(),
        data_root: data_root().to_string_lossy().into_owned(),
        saved_dir: saved_dir().to_string_lossy().into_owned(),
        saved_audio_dir: saved_audio_dir().to_string_lossy().into_owned(),
        saved_thumb_dir: saved_thumb_dir().to_string_lossy().into_owned(),
        saved_lyrics_dir: saved_lyrics_dir().to_string_lossy().into_owned(),
        saved_json_file: saved_json_file().to_string_lossy().into_owned(),
        playlists_json_file: playlists_json_file().to_string_lossy().into_owned(),
        favorites_json_file: favorites_json_file().to_string_lossy().into_owned(),
        temp_dir: temp_dir().to_string_lossy().into_owned(),
        temp_audio_dir: temp_audio_dir().to_string_lossy().into_owned(),
        temp_thumb_dir: temp_thumb_dir().to_string_lossy().into_owned(),
        temp_lyrics_dir: temp_lyrics_dir().to_string_lossy().into_owned(),
    }
}
