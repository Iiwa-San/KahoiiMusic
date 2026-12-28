use crate::models::{CloudMusicPayload, FirebaseUserInfo, PlaylistItem};
use crate::paths;
use crate::storage;
use crate::{emit_event, RUNTIME};
use base64::Engine as _;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const API_KEY: &str = "AIzaSyB4fUCZZN41WmnxGeH8jSdz1M5mi2LhLX8";
const PROJECT_ID: &str = "kahoiimusic";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthActionResult {
    pub success: bool,
    pub message: String,
    pub user: Option<FirebaseUserInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub is_syncing: bool,
    pub message: String,
}

static CURRENT_USER: Lazy<Mutex<Option<FirebaseUserInfo>>> = Lazy::new(|| Mutex::new(None));
static HTTP_CLIENT: Lazy<reqwest::Client> = Lazy::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .build()
        .expect("reqwest client")
});

static SYNC_STATUS: Lazy<Mutex<SyncStatus>> = Lazy::new(|| Mutex::new(SyncStatus::default()));
static AUTO_SYNC_INIT: AtomicBool = AtomicBool::new(false);
static IS_APPLYING_CLOUD: AtomicBool = AtomicBool::new(false);
static HAS_PENDING_UPLOAD: AtomicBool = AtomicBool::new(false);
static LAST_UPLOAD_SCHEDULE_EPOCH_MS: Lazy<Mutex<i64>> = Lazy::new(|| Mutex::new(0));
static LAST_SYNCED_USER_ID: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));
static LAST_SYNCED_UPDATED_AT: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn set_sync_status(syncing: bool, msg: impl Into<String>) {
    let m = msg.into();
    {
        let mut st = SYNC_STATUS.lock();
        st.is_syncing = syncing;
        st.message = m.clone();
    }
    emit_event(
        "sync_status_changed",
        &serde_json::json!({ "isSyncing": syncing, "message": m }).to_string(),
    );
}

pub fn get_sync_status() -> SyncStatus {
    SYNC_STATUS.lock().clone()
}

pub fn init_session_from_disk() -> Option<FirebaseUserInfo> {
    paths::ensure_directories_exist();
    let file = paths::session_json_file();
    let loaded = if let Ok(text) = fs::read_to_string(&file) {
        serde_json::from_str::<FirebaseUserInfo>(&text).ok()
    } else {
        None
    };

    if let Some(ref u) = loaded {
        let av_path = paths::avatar_png_file();
        if !av_path.exists() {
            if let Some(ref b64) = u.avatar_base64 {
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64.trim()) {
                    let _ = fs::write(&av_path, bytes);
                }
            }
        }
    }

    let is_logged = loaded.as_ref().map(|u| !u.id_token.trim().is_empty()).unwrap_or(false);
    *CURRENT_USER.lock() = loaded.clone();
    storage::set_auth_logged_in(is_logged);
    loaded
}

pub fn current_user() -> Option<FirebaseUserInfo> {
    CURRENT_USER.lock().clone()
}

pub fn is_logged_in() -> bool {
    CURRENT_USER
        .lock()
        .as_ref()
        .map(|u| !u.id_token.trim().is_empty())
        .unwrap_or(false)
}

fn save_session(user: Option<FirebaseUserInfo>, notify: bool) {
    *CURRENT_USER.lock() = user.clone();
    let file = paths::session_json_file();
    if let Some(ref u) = user {
        if u.remember_me {
            paths::ensure_directories_exist();
            if let Ok(json) = serde_json::to_string(u) {
                let _ = fs::write(&file, json);
            }
        } else {
            let _ = fs::remove_file(&file);
        }
    } else {
        let _ = fs::remove_file(&file);
    }

    let logged = user
        .as_ref()
        .map(|u| !u.id_token.trim().is_empty())
        .unwrap_or(false);
    storage::set_auth_logged_in(logged);

    if notify {
        let uid = user.as_ref().map(|u| u.local_id.clone());
        emit_event(
            "auth_state_changed",
            &serde_json::json!({ "isLoggedIn": logged, "user": user }).to_string(),
        );

        if logged {
            let mut last_uid = LAST_SYNCED_USER_ID.lock();
            if last_uid.as_deref() != uid.as_deref() {
                *last_uid = uid;
                drop(last_uid);
                RUNTIME.spawn(async {
                    trigger_auto_fetch().await;
                });
            }
        } else {
            *LAST_SYNCED_USER_ID.lock() = None;
            cancel_pending_auto_upload();
        }
    }
}

pub fn get_avatar_base64() -> Option<String> {
    let av_path = paths::avatar_png_file();
    if let Ok(bytes) = fs::read(&av_path) {
        if !bytes.is_empty() {
            return Some(base64::engine::general_purpose::STANDARD.encode(bytes));
        }
    }
    CURRENT_USER.lock().as_ref().and_then(|u| u.avatar_base64.clone())
}

pub async fn sign_up(email: &str, password: &str, remember_me: bool) -> AuthActionResult {
    let email = email.trim();
    if email.is_empty() || password.trim().is_empty() || password.len() < 6 {
        return AuthActionResult {
            success: false,
            message: "Email không hợp lệ hoặc mật khẩu phải từ 6 ký tự trở lên.".into(),
            user: None,
        };
    }
    let url = format!("https://identitytoolkit.googleapis.com/v1/accounts:signUp?key={API_KEY}");
    execute_auth_request(&url, email, password, remember_me).await
}

pub async fn sign_in(email: &str, password: &str, remember_me: bool) -> AuthActionResult {
    let email = email.trim();
    if email.is_empty() || password.trim().is_empty() {
        return AuthActionResult {
            success: false,
            message: "Vui lòng nhập email và mật khẩu.".into(),
            user: None,
        };
    }
    let url = format!(
        "https://identitytoolkit.googleapis.com/v1/accounts:signInWithPassword?key={API_KEY}"
    );
    execute_auth_request(&url, email, password, remember_me).await
}

async fn execute_auth_request(
    url: &str,
    email: &str,
    password: &str,
    remember_me: bool,
) -> AuthActionResult {
    let body = serde_json::json!({
        "email": email,
        "password": password,
        "returnSecureToken": true
    });
    match HTTP_CLIENT.post(url).json(&body).send().await {
        Ok(resp) => {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            let val: serde_json::Value = match serde_json::from_str(&text) {
                Ok(v) => v,
                Err(_) => {
                    return AuthActionResult {
                        success: false,
                        message: "Phản hồi máy chủ không hợp lệ.".into(),
                        user: None,
                    };
                }
            };

            if status.is_success() {
                let id_token = val["idToken"].as_str().unwrap_or("").to_owned();
                let email_out = val["email"].as_str().unwrap_or(email).to_owned();
                let refresh_token = val["refreshToken"].as_str().unwrap_or("").to_owned();
                let local_id = val["localId"].as_str().unwrap_or("").to_owned();
                let expires_in = val["expiresIn"]
                    .as_str()
                    .and_then(|s| s.parse::<i64>().ok())
                    .or_else(|| val["expiresIn"].as_i64())
                    .unwrap_or(3600);
                let user = FirebaseUserInfo {
                    local_id,
                    email: email_out,
                    id_token,
                    refresh_token,
                    expiry_timestamp: now_secs() + expires_in - 120,
                    remember_me,
                    avatar_base64: None,
                };
                save_session(Some(user.clone()), true);
                return AuthActionResult {
                    success: true,
                    message: "Thành công".into(),
                    user: Some(user),
                };
            }

            if let Some(msg) = val["error"]["message"].as_str() {
                let localized = if msg.contains("EMAIL_EXISTS") {
                    "Email này đã được đăng ký.".into()
                } else if msg.contains("EMAIL_NOT_FOUND")
                    || msg.contains("INVALID_LOGIN_CREDENTIALS")
                    || msg.contains("INVALID_PASSWORD")
                {
                    "Email hoặc mật khẩu không chính xác.".into()
                } else if msg.contains("CONFIGURATION_NOT_FOUND") {
                    "Chưa bật Email/Password Auth trong Firebase Console.".into()
                } else {
                    format!("Lỗi: {msg}")
                };
                return AuthActionResult {
                    success: false,
                    message: localized,
                    user: None,
                };
            }

            AuthActionResult {
                success: false,
                message: format!("Đăng nhập thất bại (Mã {})", status.as_u16()),
                user: None,
            }
        }
        Err(e) => AuthActionResult {
            success: false,
            message: format!("Lỗi kết nối: {e}"),
            user: None,
        },
    }
}

pub async fn send_password_reset_email(email: &str) -> AuthActionResult {
    let email = email.trim();
    if email.is_empty() || !email.contains('@') {
        return AuthActionResult {
            success: false,
            message: "Vui lòng nhập địa chỉ email hợp lệ.".into(),
            user: None,
        };
    }
    let url = format!("https://identitytoolkit.googleapis.com/v1/accounts:sendOobCode?key={API_KEY}");
    let body = serde_json::json!({
        "requestType": "PASSWORD_RESET",
        "email": email
    });
    match HTTP_CLIENT.post(url).json(&body).send().await {
        Ok(resp) => {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if status.is_success() {
                return AuthActionResult {
                    success: true,
                    message: "Đã gửi email khôi phục mật khẩu. Vui lòng kiểm tra hộp thư (kể cả mục Spam) của bạn.".into(),
                    user: None,
                };
            }
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(msg) = val["error"]["message"].as_str() {
                    if msg.contains("EMAIL_NOT_FOUND") {
                        return AuthActionResult {
                            success: false,
                            message: "Email này chưa được đăng ký tài khoản.".into(),
                            user: None,
                        };
                    }
                    return AuthActionResult {
                        success: false,
                        message: format!("Lỗi: {msg}"),
                        user: None,
                    };
                }
            }
            AuthActionResult {
                success: false,
                message: format!("Gửi email khôi phục thất bại (Mã {})", status.as_u16()),
                user: None,
            }
        }
        Err(e) => AuthActionResult {
            success: false,
            message: format!("Lỗi kết nối: {e}"),
            user: None,
        },
    }
}

pub async fn sign_in_with_refresh_token(refresh_token: &str, email_hint: Option<&str>) -> AuthActionResult {
    let rt = refresh_token.trim();
    if rt.is_empty() {
        return AuthActionResult {
            success: false,
            message: "Mã làm mới (refreshToken) không hợp lệ.".into(),
            user: None,
        };
    }

    let url = format!("https://securetoken.googleapis.com/v1/token?key={API_KEY}");
    let resp = match HTTP_CLIENT
        .post(&url)
        .form(&[("grant_type", "refresh_token"), ("refresh_token", rt)])
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return AuthActionResult {
                success: false,
                message: format!("Lỗi đăng nhập nhanh: {e}"),
                user: None,
            };
        }
    };

    if !resp.status().is_success() {
        return AuthActionResult {
            success: false,
            message: "Không thể xác thực phiên từ Extension.".into(),
            user: None,
        };
    }

    let val: serde_json::Value = match resp.json().await {
        Ok(v) => v,
        Err(_) => {
            return AuthActionResult {
                success: false,
                message: "Phản hồi token không hợp lệ.".into(),
                user: None,
            };
        }
    };

    let Some(new_id_token) = val["id_token"].as_str() else {
        return AuthActionResult {
            success: false,
            message: "Phản hồi token không hợp lệ.".into(),
            user: None,
        };
    };

    let new_refresh_token = val["refresh_token"].as_str().unwrap_or(rt).to_owned();
    let mut user_id = val["user_id"].as_str().unwrap_or("").to_owned();
    let expires_in = val["expires_in"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| val["expires_in"].as_i64())
        .unwrap_or(3600);

    let mut user_email = email_hint.map(|s| s.to_owned());
    let lookup_url = format!("https://identitytoolkit.googleapis.com/v1/accounts:lookup?key={API_KEY}");
    if let Ok(lr) = HTTP_CLIENT
        .post(&lookup_url)
        .json(&serde_json::json!({ "idToken": new_id_token }))
        .send()
        .await
    {
        if lr.status().is_success() {
            if let Ok(lv) = lr.json::<serde_json::Value>().await {
                if let Some(u0) = lv["users"].as_array().and_then(|a| a.first()) {
                    if let Some(em) = u0["email"].as_str() {
                        user_email = Some(em.to_owned());
                    }
                    if let Some(lid) = u0["localId"].as_str() {
                        user_id = lid.to_owned();
                    }
                }
            }
        }
    }

    let info = FirebaseUserInfo {
        local_id: user_id,
        email: user_email.unwrap_or_else(|| "user@kahoiimusic.app".into()),
        id_token: new_id_token.to_owned(),
        refresh_token: new_refresh_token,
        expiry_timestamp: now_secs() + expires_in - 120,
        remember_me: true,
        avatar_base64: None,
    };

    save_session(Some(info.clone()), true);
    AuthActionResult {
        success: true,
        message: "Đăng nhập nhanh thành công.".into(),
        user: Some(info),
    }
}

pub async fn refresh_token() -> bool {
    let rt = match CURRENT_USER.lock().as_ref() {
        Some(u) if !u.refresh_token.trim().is_empty() => u.refresh_token.clone(),
        _ => return false,
    };

    let url = format!("https://securetoken.googleapis.com/v1/token?key={API_KEY}");
    let Ok(resp) = HTTP_CLIENT
        .post(&url)
        .form(&[("grant_type", "refresh_token"), ("refresh_token", rt.as_str())])
        .send()
        .await
    else {
        return false;
    };
    if !resp.status().is_success() {
        return false;
    }
    let Ok(val) = resp.json::<serde_json::Value>().await else {
        return false;
    };
    let Some(new_id) = val["id_token"].as_str() else {
        return false;
    };
    let new_rt = val["refresh_token"].as_str().map(|s| s.to_owned());
    let expires_in = val["expires_in"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| val["expires_in"].as_i64())
        .unwrap_or(3600);

    let updated = {
        let mut guard = CURRENT_USER.lock();
        if let Some(ref mut u) = *guard {
            u.id_token = new_id.to_owned();
            if let Some(nrt) = new_rt {
                u.refresh_token = nrt;
            }
            u.expiry_timestamp = now_secs() + expires_in - 120;
            Some(u.clone())
        } else {
            None
        }
    };
    if let Some(u) = updated {
        save_session(Some(u), false);
        return true;
    }
    false
}

pub async fn get_valid_token() -> Option<String> {
    let (token, exp, has_rt) = {
        let guard = CURRENT_USER.lock();
        let u = guard.as_ref()?;
        (u.id_token.clone(), u.expiry_timestamp, !u.refresh_token.trim().is_empty())
    };
    if now_secs() >= exp && has_rt {
        let _ = refresh_token().await;
    }
    CURRENT_USER
        .lock()
        .as_ref()
        .map(|u| u.id_token.clone())
        .filter(|t| !t.trim().is_empty())
        .or(if token.trim().is_empty() { None } else { Some(token) })
}

pub async fn save_and_upload_avatar_base64(b64: &str) -> bool {
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64.trim()) else {
        return false;
    };
    paths::ensure_directories_exist();
    if fs::write(paths::avatar_png_file(), &bytes).is_err() {
        return false;
    }
    let updated = {
        let mut guard = CURRENT_USER.lock();
        if let Some(ref mut u) = *guard {
            u.avatar_base64 = Some(b64.trim().to_owned());
            Some(u.clone())
        } else {
            None
        }
    };
    if let Some(u) = updated {
        save_session(Some(u), false);
    }
    emit_event("avatar_changed", "{}");
    let _ = upload_avatar_base64(b64.trim()).await;
    true
}

pub fn save_avatar_from_base64(b64: &str) {
    let trimmed = b64.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Some(ref u) = *CURRENT_USER.lock() {
        if u.avatar_base64.as_deref() == Some(trimmed) && paths::avatar_png_file().exists() {
            return;
        }
    }
    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(trimmed) {
        paths::ensure_directories_exist();
        let _ = fs::write(paths::avatar_png_file(), &bytes);
        let updated = {
            let mut guard = CURRENT_USER.lock();
            if let Some(ref mut u) = *guard {
                u.avatar_base64 = Some(trimmed.to_owned());
                Some(u.clone())
            } else {
                None
            }
        };
        if let Some(u) = updated {
            save_session(Some(u), false);
        }
        emit_event("avatar_changed", "{}");
    }
}

pub async fn upload_avatar_base64(b64: &str) -> bool {
    let local_id = match CURRENT_USER.lock().as_ref() {
        Some(u) if !u.local_id.trim().is_empty() => u.local_id.clone(),
        _ => return false,
    };
    let Some(token) = get_valid_token().await else {
        return false;
    };
    let url = format!(
        "https://firestore.googleapis.com/v1/projects/{PROJECT_ID}/databases/(default)/documents/users/{local_id}?updateMask.fieldPaths=avatarBase64&key={API_KEY}"
    );
    let body = serde_json::json!({
        "fields": {
            "avatarBase64": { "stringValue": b64 }
        }
    });
    match HTTP_CLIENT.patch(&url).bearer_auth(&token).json(&body).send().await {
        Ok(r) => r.status().is_success(),
        Err(_) => false,
    }
}

pub fn sign_out(except_video_id: Option<&str>) {
    storage::saved_clear_all(except_video_id);
    storage::history_clear(except_video_id);
    storage::playlists_clear_all();
    let _ = fs::remove_file(paths::avatar_png_file());
    save_session(None, true);
    emit_event("avatar_changed", "{}");
}

// ---------- Cloud Sync ----------

pub fn get_current_local_payload() -> CloudMusicPayload {
    CloudMusicPayload {
        playlists: Vec::new(),
        saved_tracks: storage::saved_get(),
        history: storage::history_get(),
        deleted_history_ids: storage::history_get_deleted_ids(),
        favorites: storage::favorites_get(),
        collections: storage::playlists_get(),
        updated_at: chrono::Utc::now().to_rfc3339(),
    }
}

pub fn initialize_auto_sync() {
    if AUTO_SYNC_INIT.swap(true, Ordering::SeqCst) {
        return;
    }

    if let Some(u) = current_user() {
        if !u.id_token.trim().is_empty() {
            *LAST_SYNCED_USER_ID.lock() = Some(u.local_id.clone());
            RUNTIME.spawn(async {
                trigger_auto_fetch().await;
            });
        }
    }

    // Background ticker: handles debounced auto-upload (2.5s) and periodic cloud poll (10s)
    RUNTIME.spawn(async {
        let mut tick_count: u64 = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            tick_count += 1;

            if HAS_PENDING_UPLOAD.load(Ordering::SeqCst)
                && !IS_APPLYING_CLOUD.load(Ordering::SeqCst)
                && is_logged_in()
            {
                let scheduled_at = *LAST_UPLOAD_SCHEDULE_EPOCH_MS.lock();
                if now_millis() - scheduled_at >= 2500 {
                    HAS_PENDING_UPLOAD.store(false, Ordering::SeqCst);
                    let payload = get_current_local_payload();
                    let _ = sync_upload(payload).await;
                }
            }

            if tick_count % 10 == 0
                && !IS_APPLYING_CLOUD.load(Ordering::SeqCst)
                && !SYNC_STATUS.lock().is_syncing
                && !HAS_PENDING_UPLOAD.load(Ordering::SeqCst)
                && is_logged_in()
            {
                check_and_fetch_cloud_updates().await;
            }
        }
    });
}

pub fn request_auto_upload() {
    if IS_APPLYING_CLOUD.load(Ordering::SeqCst) || !is_logged_in() {
        return;
    }
    *LAST_UPLOAD_SCHEDULE_EPOCH_MS.lock() = now_millis();
    HAS_PENDING_UPLOAD.store(true, Ordering::SeqCst);
}

pub fn cancel_pending_auto_upload() {
    HAS_PENDING_UPLOAD.store(false, Ordering::SeqCst);
}

pub fn flush_sync_on_exit() {
    if !HAS_PENDING_UPLOAD.load(Ordering::SeqCst) || !is_logged_in() {
        cancel_pending_auto_upload();
        return;
    }
    cancel_pending_auto_upload();
    let payload = get_current_local_payload();
    let _ = RUNTIME.block_on(async {
        let _ = tokio::time::timeout(Duration::from_millis(250), sync_upload(payload)).await;
    });
}

pub async fn check_and_fetch_cloud_updates() {
    let local_id = match CURRENT_USER.lock().as_ref() {
        Some(u) if !u.local_id.trim().is_empty() && !u.id_token.trim().is_empty() => u.local_id.clone(),
        _ => return,
    };
    let Some(token) = get_valid_token().await else {
        return;
    };
    let url = format!(
        "https://firestore.googleapis.com/v1/projects/{PROJECT_ID}/databases/(default)/documents/users/{local_id}?key={API_KEY}"
    );
    let Ok(resp) = HTTP_CLIENT.get(&url).bearer_auth(&token).send().await else {
        return;
    };
    if !resp.status().is_success() {
        return;
    }
    let Ok(doc) = resp.json::<serde_json::Value>().await else {
        return;
    };
    let cloud_updated_at = doc["fields"]["updatedAt"]["stringValue"].as_str().map(|s| s.to_owned());
    if let Some(json_str) = doc["fields"]["musicDataJson"]["stringValue"].as_str() {
        if let Some(ref cu) = cloud_updated_at {
            if LAST_SYNCED_UPDATED_AT.lock().as_deref() == Some(cu.as_str()) {
                return;
            }
        }
        if let Ok(payload) = serde_json::from_str::<CloudMusicPayload>(json_str) {
            if LAST_SYNCED_UPDATED_AT.lock().as_deref() == Some(payload.updated_at.as_str()) {
                return;
            }
            *LAST_SYNCED_UPDATED_AT.lock() = cloud_updated_at.or_else(|| Some(payload.updated_at.clone()));
            IS_APPLYING_CLOUD.store(true, Ordering::SeqCst);
            apply_cloud_payload(&payload);
            IS_APPLYING_CLOUD.store(false, Ordering::SeqCst);
        }
    }
}

pub async fn sync_fetch() -> Option<CloudMusicPayload> {
    let local_id = match CURRENT_USER.lock().as_ref() {
        Some(u) if !u.local_id.trim().is_empty() && !u.id_token.trim().is_empty() => u.local_id.clone(),
        _ => return None,
    };

    set_sync_status(true, "Đang tải dữ liệu từ đám mây...");
    let mut token = match get_valid_token().await {
        Some(t) => t,
        None => {
            set_sync_status(false, "Phiên đăng nhập hết hạn");
            return None;
        }
    };

    let url = format!(
        "https://firestore.googleapis.com/v1/projects/{PROJECT_ID}/databases/(default)/documents/users/{local_id}?key={API_KEY}"
    );

    let mut resp = match HTTP_CLIENT.get(&url).bearer_auth(&token).send().await {
        Ok(r) => r,
        Err(e) => {
            set_sync_status(false, format!("Lỗi tải đám mây: {e}"));
            return None;
        }
    };

    if resp.status().as_u16() == 401 && refresh_token().await {
        if let Some(t2) = get_valid_token().await {
            token = t2;
            if let Ok(r2) = HTTP_CLIENT.get(&url).bearer_auth(&token).send().await {
                resp = r2;
            }
        }
    }

    if !resp.status().is_success() {
        let msg = match resp.status().as_u16() {
            404 => "Chưa có dữ liệu trên đám mây".to_owned(),
            403 => "Lỗi 403: Chưa mở quyền (Rules) trong Firestore Database.".to_owned(),
            code => format!("Tải đám mây thất bại (Mã {code})"),
        };
        set_sync_status(false, msg);
        return None;
    }

    let Ok(doc) = resp.json::<serde_json::Value>().await else {
        set_sync_status(false, "Dữ liệu đám mây rỗng");
        return None;
    };

    if let Some(av) = doc["fields"]["avatarBase64"]["stringValue"].as_str() {
        if !av.trim().is_empty() {
            save_avatar_from_base64(av);
        }
    }

    if let Some(json_str) = doc["fields"]["musicDataJson"]["stringValue"].as_str() {
        if let Ok(payload) = serde_json::from_str::<CloudMusicPayload>(json_str) {
            *LAST_SYNCED_UPDATED_AT.lock() = Some(payload.updated_at.clone());
            set_sync_status(
                false,
                format!("Tải đám mây thành công lúc {}", chrono::Local::now().format("%H:%M")),
            );
            return Some(payload);
        }
    }

    set_sync_status(false, "Dữ liệu đám mây rỗng");
    None
}

pub async fn sync_upload(payload: CloudMusicPayload) -> bool {
    let local_id = match CURRENT_USER.lock().as_ref() {
        Some(u) if !u.local_id.trim().is_empty() && !u.id_token.trim().is_empty() => u.local_id.clone(),
        _ => return false,
    };

    set_sync_status(true, "Đang lưu lên đám mây...");
    let mut token = match get_valid_token().await {
        Some(t) => t,
        None => {
            set_sync_status(false, "Phiên đăng nhập hết hạn");
            return false;
        }
    };

    let url = format!(
        "https://firestore.googleapis.com/v1/projects/{PROJECT_ID}/databases/(default)/documents/users/{local_id}?updateMask.fieldPaths=musicDataJson&updateMask.fieldPaths=updatedAt&key={API_KEY}"
    );
    let music_data_json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
    let body = serde_json::json!({
        "fields": {
            "musicDataJson": { "stringValue": music_data_json },
            "updatedAt": { "stringValue": payload.updated_at }
        }
    });

    let mut resp = match HTTP_CLIENT.patch(&url).bearer_auth(&token).json(&body).send().await {
        Ok(r) => r,
        Err(e) => {
            set_sync_status(false, format!("Lỗi lưu đám mây: {e}"));
            return false;
        }
    };

    if resp.status().as_u16() == 401 && refresh_token().await {
        if let Some(t2) = get_valid_token().await {
            token = t2;
            if let Ok(r2) = HTTP_CLIENT.patch(&url).bearer_auth(&token).json(&body).send().await {
                resp = r2;
            }
        }
    }

    if resp.status().is_success() {
        *LAST_SYNCED_UPDATED_AT.lock() = Some(payload.updated_at);
        set_sync_status(
            false,
            format!("Đã tự động lưu đám mây lúc {}", chrono::Local::now().format("%H:%M")),
        );
        return true;
    }

    let msg = match resp.status().as_u16() {
        403 => "Lỗi 403: Chưa mở quyền (Rules) trong Firestore Database.".to_owned(),
        404 => "Lỗi 404: Chưa tạo Firestore Database trên Firebase Console.".to_owned(),
        code => format!("Lưu đám mây không thành công (Mã {code})"),
    };
    set_sync_status(false, msg);
    false
}

pub fn apply_cloud_payload(payload: &CloudMusicPayload) {
    storage::history_merge(&payload.history, &payload.deleted_history_ids);
    for col in &payload.collections {
        storage::playlists_add_or_merge(col.clone());
    }
    if !payload.favorites.is_empty() {
        storage::favorites_merge(&payload.favorites);
    }
    if !payload.saved_tracks.is_empty() {
        storage::saved_merge(&payload.saved_tracks);
        let missing: Vec<PlaylistItem> = payload
            .saved_tracks
            .iter()
            .filter(|t| storage::find_saved_audio_file(&t.id).is_none())
            .cloned()
            .collect();
        if !missing.is_empty() {
            emit_event(
                "sync_missing_tracks",
                &serde_json::json!({ "count": missing.len() }).to_string(),
            );
            for t in missing {
                storage::saved_save_track_async(t, String::new());
            }
        }
    }
}

pub async fn trigger_auto_fetch() {
    if !is_logged_in() || SYNC_STATUS.lock().is_syncing {
        IS_APPLYING_CLOUD.store(false, Ordering::SeqCst);
        return;
    }
    cancel_pending_auto_upload();
    IS_APPLYING_CLOUD.store(true, Ordering::SeqCst);
    if let Some(payload) = sync_fetch().await {
        apply_cloud_payload(&payload);
    }
    tokio::time::sleep(Duration::from_millis(800)).await;
    IS_APPLYING_CLOUD.store(false, Ordering::SeqCst);
    cancel_pending_auto_upload();
}

pub async fn trigger_manual_sync() {
    if !is_logged_in() {
        return;
    }
    cancel_pending_auto_upload();
    trigger_auto_fetch().await;
    let merged = get_current_local_payload();
    let _ = sync_upload(merged).await;
}
