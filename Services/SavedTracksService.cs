using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using KahoiiMusic.Models;

namespace KahoiiMusic.Services
{
    public class SavedTracksService
    {
        private static readonly Lazy<SavedTracksService> _instance = new Lazy<SavedTracksService>(() => new SavedTracksService());
        public static SavedTracksService Instance => _instance.Value;

        private readonly ConcurrentDictionary<string, Action<bool, string>> _pendingCallbacks =
            new ConcurrentDictionary<string, Action<bool, string>>(StringComparer.Ordinal);

        public bool IsSavingTrack
        {
            get
            {
                RustCore.EnsureInitialized();
                return RustCore.kahoii_saved_is_saving() != 0;
            }
        }

        public event EventHandler SavedTracksChanged;

        private SavedTracksService()
        {
            RustCore.RegisterEventHandler("saved_tracks_changed", _ =>
            {
                RustCore.PostToUi(() => SavedTracksChanged?.Invoke(this, EventArgs.Empty));
            });
            RustCore.RegisterEventHandler("save_track_done", payload =>
            {
                var dict = RustCore.DeserializeJson<Dictionary<string, object>>(payload);
                if (dict != null && dict.TryGetValue("requestId", out var ridObj) && ridObj is string rid && !string.IsNullOrEmpty(rid))
                {
                    if (_pendingCallbacks.TryRemove(rid, out var cb))
                    {
                        bool ok = dict.TryGetValue("success", out var sObj) && sObj is bool b && b;
                        string msg = dict.TryGetValue("message", out var mObj) ? mObj?.ToString() : "";
                        cb?.Invoke(ok, msg);
                    }
                }
            });
        }

        public void CancelAllDownloads()
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_saved_cancel_downloads();
        }

        public List<PlaylistItem> GetSavedTracks()
        {
            RustCore.EnsureInitialized();
            string json = RustCore.ConsumeUtf8(RustCore.kahoii_saved_get_json());
            return RustCore.DeserializeJson<List<PlaylistItem>>(json) ?? new List<PlaylistItem>();
        }

        public void UpdateTitleAndAuthor(string videoId, string newTitle, string newAuthor)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_saved_update_track(RustCore.ToUtf8(videoId), RustCore.ToUtf8(newTitle), RustCore.ToUtf8(newAuthor), 0);
        }

        public string GetTrackTitle(string videoId)
        {
            var m = GetSavedTracks().Find(x => string.Equals(x.Id, videoId, StringComparison.OrdinalIgnoreCase));
            return (m != null && !string.IsNullOrWhiteSpace(m.Title) && m.Title != "None" && m.Title != "NA") ? m.Title : null;
        }

        public string GetTrackAuthor(string videoId)
        {
            var m = GetSavedTracks().Find(x => string.Equals(x.Id, videoId, StringComparison.OrdinalIgnoreCase));
            return (m != null && !string.IsNullOrWhiteSpace(m.Author)) ? m.Author : null;
        }

        public int GetTrackDuration(string videoId)
        {
            var m = GetSavedTracks().Find(x => string.Equals(x.Id, videoId, StringComparison.OrdinalIgnoreCase));
            return m != null ? m.DurationSeconds : 0;
        }

        public void UpdateDuration(string videoId, int duration)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_saved_update_track(RustCore.ToUtf8(videoId), null, null, duration);
        }

        public bool IsTrackSaved(string videoId)
        {
            if (string.IsNullOrWhiteSpace(videoId)) return false;
            RustCore.EnsureInitialized();
            return RustCore.kahoii_saved_is_saved(RustCore.ToUtf8(videoId)) != 0;
        }

        public bool IsInSavedList(string videoId)
        {
            if (string.IsNullOrWhiteSpace(videoId)) return false;
            RustCore.EnsureInitialized();
            return RustCore.kahoii_saved_is_in_list(RustCore.ToUtf8(videoId)) != 0;
        }

        public void MergeSavedTracks(List<PlaylistItem> cloudTracks)
        {
            if (cloudTracks == null || cloudTracks.Count == 0) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_saved_merge_json(RustCore.ToUtf8(RustCore.SerializeJson(cloudTracks)));
        }

        public string FindSavedAudioFile(string videoId)
        {
            if (string.IsNullOrWhiteSpace(videoId)) return null;
            RustCore.EnsureInitialized();
            return RustCore.ConsumeUtf8(RustCore.kahoii_saved_find_audio(RustCore.ToUtf8(videoId)));
        }

        public string FindSavedThumbFile(string videoId)
        {
            if (string.IsNullOrWhiteSpace(videoId)) return null;
            RustCore.EnsureInitialized();
            return RustCore.ConsumeUtf8(RustCore.kahoii_saved_find_thumb(RustCore.ToUtf8(videoId)));
        }

        public void SaveTrackAsync(PlaylistItem item, Action<bool, string> callback = null)
        {
            if (item == null || string.IsNullOrWhiteSpace(item.Id))
            {
                callback?.Invoke(false, "Thông tin bài hát không hợp lệ.");
                return;
            }
            RustCore.EnsureInitialized();
            string rid = Guid.NewGuid().ToString("N");
            if (callback != null) _pendingCallbacks[rid] = callback;
            RustCore.kahoii_saved_save_async(RustCore.ToUtf8(RustCore.SerializeJson(item)), RustCore.ToUtf8(rid));
        }

        public bool DeleteSavedTrack(string videoId)
        {
            if (string.IsNullOrWhiteSpace(videoId)) return false;
            RustCore.EnsureInitialized();
            return RustCore.kahoii_saved_delete(RustCore.ToUtf8(videoId)) != 0;
        }

        public void ClearAllSaved(string exceptVideoId = null)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_saved_clear_all(RustCore.ToUtf8(exceptVideoId));
        }
    }
}
