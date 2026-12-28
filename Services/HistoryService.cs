using System;
using System.Collections.Generic;
using KahoiiMusic.Models;

namespace KahoiiMusic.Services
{
    public enum ArtworkDisplayMode
    {
        VinylRecord = 0,
        RoundedCard = 1
    }

    internal class RustAppSettings
    {
        public bool AutoCleanTempOnExit { get; set; }
        public int LyricsDelayOffsetMs { get; set; }
        public int LyricsRomanizationMode { get; set; } = 1;
        public int LyricsFontSizeLevel { get; set; } = 1;
        public int ArtworkDisplayMode { get; set; }
        public bool IsMaximizedMode { get; set; }
        public float Volume { get; set; } = 1.0f;
    }

    public static class HistoryService
    {
        public static event EventHandler HistoryChanged;
        public static event EventHandler SettingsChanged;

        static HistoryService()
        {
            RustCore.RegisterEventHandler("history_changed", _ =>
            {
                RustCore.PostToUi(() => HistoryChanged?.Invoke(null, EventArgs.Empty));
            });
            RustCore.RegisterEventHandler("settings_changed", _ =>
            {
                RustCore.PostToUi(() => SettingsChanged?.Invoke(null, EventArgs.Empty));
            });
        }

        private static RustAppSettings GetSettings()
        {
            RustCore.EnsureInitialized();
            string json = RustCore.ConsumeUtf8(RustCore.kahoii_settings_get_json());
            return RustCore.DeserializeJson<RustAppSettings>(json) ?? new RustAppSettings();
        }

        private static void SaveSettings(RustAppSettings s, bool notify)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_settings_set_json(RustCore.ToUtf8(RustCore.SerializeJson(s)), notify ? 1 : 0);
        }

        public static bool IsMaximizedMode
        {
            get => GetSettings().IsMaximizedMode;
            set
            {
                var s = GetSettings();
                if (s.IsMaximizedMode != value) { s.IsMaximizedMode = value; SaveSettings(s, false); }
            }
        }

        public static float Volume
        {
            get => GetSettings().Volume;
            set
            {
                var s = GetSettings();
                float clamped = Math.Max(0.0f, Math.Min(1.0f, value));
                if (Math.Abs(s.Volume - clamped) > 0.005f) { s.Volume = clamped; SaveSettings(s, false); }
            }
        }

        public static void SaveSettingsImmediately()
        {
            SaveSettings(GetSettings(), false);
        }

        public static int LyricsDelayOffsetMs
        {
            get => GetSettings().LyricsDelayOffsetMs;
            set
            {
                var s = GetSettings();
                if (s.LyricsDelayOffsetMs != value) { s.LyricsDelayOffsetMs = value; SaveSettings(s, true); }
            }
        }

        public static int LyricsRomanizationMode
        {
            get => GetSettings().LyricsRomanizationMode;
            set
            {
                var s = GetSettings();
                if (s.LyricsRomanizationMode != value) { s.LyricsRomanizationMode = value; SaveSettings(s, true); }
            }
        }

        public static int LyricsFontSizeLevel
        {
            get => GetSettings().LyricsFontSizeLevel;
            set
            {
                var s = GetSettings();
                int clamped = Math.Max(0, Math.Min(2, value));
                if (s.LyricsFontSizeLevel != clamped) { s.LyricsFontSizeLevel = clamped; SaveSettings(s, true); }
            }
        }

        public static ArtworkDisplayMode ArtworkMode
        {
            get => (ArtworkDisplayMode)GetSettings().ArtworkDisplayMode;
            set
            {
                var s = GetSettings();
                int val = (int)value;
                if (s.ArtworkDisplayMode != val) { s.ArtworkDisplayMode = val; SaveSettings(s, true); }
            }
        }

        public static bool AutoCleanTempOnExit
        {
            get => GetSettings().AutoCleanTempOnExit;
            set
            {
                var s = GetSettings();
                if (s.AutoCleanTempOnExit != value) { s.AutoCleanTempOnExit = value; SaveSettings(s, true); }
            }
        }

        public static List<PlaylistItem> GetHistory()
        {
            RustCore.EnsureInitialized();
            string json = RustCore.ConsumeUtf8(RustCore.kahoii_history_get_json());
            return RustCore.DeserializeJson<List<PlaylistItem>>(json) ?? new List<PlaylistItem>();
        }

        public static List<string> GetDeletedHistoryIds()
        {
            RustCore.EnsureInitialized();
            string json = RustCore.ConsumeUtf8(RustCore.kahoii_history_get_deleted_ids_json());
            return RustCore.DeserializeJson<List<string>>(json) ?? new List<string>();
        }

        public static string GetTrackTitle(string id)
        {
            var m = GetHistory().Find(x => string.Equals(x.Id, id, StringComparison.OrdinalIgnoreCase));
            return (m != null && !string.IsNullOrWhiteSpace(m.Title) && m.Title != "None" && m.Title != "NA" && !m.Title.StartsWith("Bài ")) ? m.Title : null;
        }

        public static string GetTrackAuthor(string id)
        {
            var m = GetHistory().Find(x => string.Equals(x.Id, id, StringComparison.OrdinalIgnoreCase));
            return (m != null && !string.IsNullOrWhiteSpace(m.Author)) ? m.Author : null;
        }

        public static int GetTrackDuration(string id)
        {
            var m = GetHistory().Find(x => string.Equals(x.Id, id, StringComparison.OrdinalIgnoreCase));
            return m != null ? m.DurationSeconds : 0;
        }

        public static void UpdateDuration(string id, int duration)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_history_update(RustCore.ToUtf8(id), null, null, duration);
        }

        public static void AddTrack(PlaylistItem item)
        {
            if (item == null) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_history_add_json(RustCore.ToUtf8(RustCore.SerializeJson(item)));
        }

        public static void UpdateTrackInfoOnly(PlaylistItem item)
        {
            if (item == null) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_history_update(RustCore.ToUtf8(item.Id), RustCore.ToUtf8(item.Title), null, item.DurationSeconds);
        }

        public static void UpdateTitleAndAuthor(string id, string newTitle, string newAuthor)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_history_update(RustCore.ToUtf8(id), RustCore.ToUtf8(newTitle), RustCore.ToUtf8(newAuthor), 0);
        }

        public static void UpdateTitle(string id, string newTitle)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_history_update(RustCore.ToUtf8(id), RustCore.ToUtf8(newTitle), null, 0);
        }

        public static bool ContainsTrack(string id)
        {
            return !string.IsNullOrWhiteSpace(id) && GetHistory().Exists(x => string.Equals(x.Id, id, StringComparison.OrdinalIgnoreCase));
        }

        public static HashSet<string> GetHistoryIdSet()
        {
            var set = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var it in GetHistory()) if (!string.IsNullOrWhiteSpace(it.Id)) set.Add(it.Id);
            return set;
        }

        public static void RemoveTrack(string id)
        {
            RustCore.EnsureInitialized();
            var protectedIds = AudioPlayerService.Instance != null ? new List<string>(AudioPlayerService.Instance.GetProtectedTrackIdSet()) : new List<string>();
            RustCore.kahoii_history_remove(RustCore.ToUtf8(id), RustCore.ToUtf8(RustCore.SerializeJson(protectedIds)));
        }

        public static void ClearHistory(string exceptVideoId = null)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_history_clear(RustCore.ToUtf8(exceptVideoId));
        }

        public static void MergeHistory(List<PlaylistItem> cloudHistory, List<string> cloudDeletedIds = null)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_history_merge(
                RustCore.ToUtf8(RustCore.SerializeJson(cloudHistory ?? new List<PlaylistItem>())),
                RustCore.ToUtf8(RustCore.SerializeJson(cloudDeletedIds ?? new List<string>()))
            );
        }

        public static void DeleteCachedAudioForTrack(string id)
        {
            RustCore.EnsureInitialized();
            var protectedIds = AudioPlayerService.Instance != null ? new List<string>(AudioPlayerService.Instance.GetProtectedTrackIdSet()) : new List<string>();
            RustCore.kahoii_delete_cached_audio(RustCore.ToUtf8(id), RustCore.ToUtf8(RustCore.SerializeJson(protectedIds)));
        }

        public static void CleanNonHistoryTempFiles(bool forceCleanAll = false)
        {
            RustCore.EnsureInitialized();
            var protectedIds = AudioPlayerService.Instance != null ? new List<string>(AudioPlayerService.Instance.GetProtectedTrackIdSet()) : new List<string>();
            RustCore.kahoii_clean_temp_files(forceCleanAll ? 1 : 0, RustCore.ToUtf8(RustCore.SerializeJson(protectedIds)));
        }
    }
}
