using System;
using System.Collections.Concurrent;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;

namespace KahoiiMusic.Services
{
    internal static class RustCore
    {
        private const string DllName = "kahoii_core.dll";

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        internal delegate void NativeEventCallback(IntPtr eventNamePtr, IntPtr payloadJsonPtr, IntPtr userData);

        // --- Core ---
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_free_string(IntPtr ptr);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_core_version();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_set_event_callback(NativeEventCallback cb, IntPtr userData);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_init(byte[] baseDir, int isDevHint, int isLoggedIn);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_paths_json();

        // --- Settings ---
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_settings_get_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_settings_set_json(byte[] json, int notify);

        // --- History & Temp ---
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_history_set_logged_in(int loggedIn);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_history_get_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_history_get_deleted_ids_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_history_add_json(byte[] itemJson);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_history_update(byte[] id, byte[] title, byte[] author, int duration);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_history_remove(byte[] id, byte[] protectedIdsJson);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_history_clear(byte[] exceptVideoId);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_history_merge(byte[] cloudHistoryJson, byte[] cloudDeletedJson);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_clean_temp_files(int forceCleanAll, byte[] protectedAudioIdsJson);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_delete_cached_audio(byte[] id, byte[] protectedIdsJson);

        // --- Favorites ---
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_favorites_get_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_favorites_is_favorite(byte[] id);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_favorites_toggle_json(byte[] itemJson);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_favorites_add_json(byte[] itemJson);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_favorites_remove(byte[] id);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_favorites_clear();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_favorites_merge_json(byte[] cloudJson);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_favorites_reload();

        // --- Playlists ---
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_playlists_get_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_playlists_save_json(byte[] name, byte[] itemsJson);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_playlists_clear_all();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_playlists_delete(byte[] id);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_playlists_rename(byte[] id, byte[] newName);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_playlists_add_track_json(byte[] playlistId, byte[] itemJson);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_playlists_remove_track(byte[] playlistId, byte[] videoId);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_playlists_add_or_merge_json(byte[] colJson);

        // --- Saved Tracks ---
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_saved_get_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_saved_is_saving();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_saved_is_in_list(byte[] id);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_saved_is_saved(byte[] id);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_saved_find_audio(byte[] id);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_saved_find_thumb(byte[] id);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_saved_update_track(byte[] id, byte[] title, byte[] author, int duration);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_saved_merge_json(byte[] cloudJson);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_saved_delete(byte[] id);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_saved_clear_all(byte[] exceptId);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_saved_save_async(byte[] itemJson, byte[] requestId);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_saved_cancel_downloads();

        // --- Firebase Auth & Sync ---
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_auth_current_user_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_auth_is_logged_in();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_auth_get_avatar_base64();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_auth_sign_up_json(byte[] email, byte[] password, int rememberMe);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_auth_sign_in_json(byte[] email, byte[] password, int rememberMe);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_auth_reset_password_json(byte[] email);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_auth_sign_in_refresh_token_json(byte[] refreshToken, byte[] emailHint);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_auth_get_valid_token();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_auth_refresh_token();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_auth_save_avatar_base64(byte[] b64);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_auth_sign_out(byte[] exceptVideoId);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_sync_init_auto();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_sync_get_status_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_sync_trigger_manual();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_sync_trigger_auto_fetch();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_sync_request_upload();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_sync_flush_on_exit();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_sync_upload_json(byte[] payloadJson);

        // --- YouTube Search ---
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_yt_search_batch_json(byte[] query, byte[] continuationToken);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_yt_search_structured_json(byte[] query);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_yt_discovery_feed_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_yt_artist_profile_json(byte[] artistJson);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_yt_get_cached_artist(byte[] videoId);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_yt_queue_resolve_artist(byte[] videoId);

        // --- Lyrics ---
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_lyrics_fetch_json(byte[] videoId, byte[] title, byte[] artist, int durationSeconds, int forceRefresh);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_lyrics_prefetch(byte[] videoId, byte[] title, byte[] artist, int durationSeconds);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_lyrics_purge_cache(byte[] videoId);

        // --- Player ---
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_player_snapshot_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_player_get_playlist_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_player_get_session_playlist_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_play();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_pause();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_toggle_play_pause();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_stop_and_clear();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_set_volume(float vol);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_seek_ms(long ms);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_seek_normalized(float progress);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_set_loop_mode(int mode);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_load_and_play(byte[] input, int preserveQueueSource);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_play_track_at_index(int index, int debounce);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_play_next(int debounce);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_play_random_next(int debounce);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_play_previous(int debounce);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_play_list_json(byte[] itemsJson, int startIndex, int source, byte[] playlistTitle, byte[] playlistId, int isFromHistory);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_set_playlist_json(byte[] itemsJson, int initialIndex, byte[] playlistTitle, byte[] playlistId);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_add_to_playlist_json(byte[] itemJson);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_remove_from_playlist(int index);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_remove_track_by_id(byte[] trackId);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_clear_playlist();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_retain_only_current();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_restore_session_playlist(int index);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_enqueue_and_play(byte[] videoId, byte[] title, byte[] author, int durationSeconds, byte[] customUrl);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_load_playlist_async(byte[] playlistUrl, byte[] currentVideoId, int playFirstIfNoVideo);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_load_playlist_queue_only(byte[] playlistUrl);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_load_single_track_queue_only(byte[] videoId);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_enqueue_track_list_json(byte[] videoIdsJson, byte[] currentVideoId, byte[] currentTitle, byte[] currentAuthor, int currentDur, byte[] playlistTitle);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_resolve_missing_durations(byte[] listId, byte[] playlistUrl);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_maintain_cache(byte[] currentFile);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_clean_unused_temp(byte[] currentFile);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_player_notify_device_changed();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_player_clean_display_title(byte[] title);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_player_clean_author(byte[] author);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_player_extract_video_id(byte[] url);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_player_extract_list_id(byte[] url);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_player_find_yt_dlp();

        // --- Audio DSP & Spectrum ---
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_audio_get_effects_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_audio_set_effects_json(byte[] json, int save);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_audio_get_presets_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int kahoii_audio_get_spectrum([Out] float[] outPtr, int maxLen);

        // --- YouTube Music Account Sync & Radio ---
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_yt_radio_json(byte[] videoId);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_ytm_status_json();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr kahoii_ytm_connect_cookie_json(byte[] cookie, byte[] authUser);
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_ytm_disconnect();
        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void kahoii_ytm_sync_now();

        private static readonly JavaScriptSerializer _json = new JavaScriptSerializer { MaxJsonLength = int.MaxValue };
        private static NativeEventCallback _pinnedCallback;
        private static bool _initialized;
        private static readonly object _initLock = new object();
        private static readonly ConcurrentDictionary<string, Action<string>> _handlers =
            new ConcurrentDictionary<string, Action<string>>(StringComparer.Ordinal);
        private static SynchronizationContext _uiCtx;

        internal static void CaptureUiContext()
        {
            if (SynchronizationContext.Current != null)
            {
                _uiCtx = SynchronizationContext.Current;
            }
        }

        internal static void EnsureInitialized()
        {
            if (_initialized) return;
            lock (_initLock)
            {
                if (_initialized) return;
                CaptureUiContext();
                _pinnedCallback = OnNativeEvent;
                kahoii_set_event_callback(_pinnedCallback, IntPtr.Zero);
                kahoii_init(
                    ToUtf8(AppDomain.CurrentDomain.BaseDirectory),
                    AppEnvironment.IsDev ? 1 : 0,
                    0
                );
                _initialized = true;
            }
        }

        internal static void PostToUi(Action action)
        {
            if (action == null) return;
            var ctx = _uiCtx;
            if (ctx != null)
            {
                ctx.Post(_ => { try { action(); } catch { } }, null);
            }
            else
            {
                try { action(); } catch { }
            }
        }

        internal static void RegisterEventHandler(string eventName, Action<string> handler)
        {
            EnsureInitialized();
            _handlers[eventName] = handler;
        }

        private static void OnNativeEvent(IntPtr eventNamePtr, IntPtr payloadJsonPtr, IntPtr userData)
        {
            try
            {
                string ev = PtrToUtf8(eventNamePtr);
                if (string.IsNullOrEmpty(ev)) return;
                string payload = PtrToUtf8(payloadJsonPtr) ?? "{}";
                if (_handlers.TryGetValue(ev, out var handler))
                {
                    handler?.Invoke(payload);
                }
            }
            catch { }
        }

        internal static string ConsumeUtf8(IntPtr ptr)
        {
            if (ptr == IntPtr.Zero) return null;
            try
            {
                return PtrToUtf8(ptr);
            }
            finally
            {
                kahoii_free_string(ptr);
            }
        }

        internal static string PtrToUtf8(IntPtr ptr)
        {
            if (ptr == IntPtr.Zero) return null;
            int len = 0;
            while (Marshal.ReadByte(ptr, len) != 0) len++;
            if (len == 0) return string.Empty;
            byte[] buf = new byte[len];
            Marshal.Copy(ptr, buf, 0, len);
            return Encoding.UTF8.GetString(buf);
        }

        internal static byte[] ToUtf8(string s)
        {
            if (s == null) return null;
            int byteCount = Encoding.UTF8.GetByteCount(s);
            byte[] buf = new byte[byteCount + 1];
            Encoding.UTF8.GetBytes(s, 0, s.Length, buf, 0);
            buf[byteCount] = 0;
            return buf;
        }

        internal static string SerializeJson(object obj) => _json.Serialize(obj);
        internal static T DeserializeJson<T>(string json) => string.IsNullOrEmpty(json) ? default(T) : _json.Deserialize<T>(json);
    }
}
