using System;
using System.Collections.Generic;
using System.Diagnostics;
using KahoiiMusic.Models;

namespace KahoiiMusic.Services
{
    public enum ActiveQueueSource
    {
        Playlist = 0,
        History = 1,
        Saved = 2,
        Favorites = 3,
        Collection = 4
    }

    public class TrackLoadedEventArgs : EventArgs
    {
        public string VideoId { get; set; }
        public string Title { get; set; }
        public string Author { get; set; }
        public TimeSpan Duration { get; set; }
    }

    internal class RustPlayerSnapshot
    {
        public bool HasTrack { get; set; }
        public bool IsPlaying { get; set; }
        public bool IsLoading { get; set; }
        public bool IsDownloadingOrPreloading { get; set; }
        public string CurrentVideoId { get; set; }
        public string CurrentTitle { get; set; }
        public string CurrentAuthor { get; set; }
        public string CurrentPlaylistId { get; set; }
        public string CurrentPlaylistTitle { get; set; }
        public int CurrentPlaylistIndex { get; set; }
        public bool HasPlaylist { get; set; }
        public bool HasSessionPlaylist { get; set; }
        public bool CanPlayNext { get; set; }
        public bool CanPlayPrevious { get; set; }
        public int LoopMode { get; set; }
        public bool IsLooping { get; set; }
        public bool IsPlayingFromHistory { get; set; }
        public int QueueSource { get; set; }
        public long PositionMs { get; set; }
        public long DurationMs { get; set; }
        public float Progress { get; set; }
        public float Volume { get; set; }
    }

    public class AudioPlayerService : IDisposable
    {
        public static AudioPlayerService Instance { get; private set; }

        public event EventHandler<string> AuthorChanged;
        public event EventHandler<string> StatusMessageChanged;
        public event EventHandler<string> TitleChanged;
        public event EventHandler<string> ThumbnailUrlReady;
        public event EventHandler<TrackLoadedEventArgs> TrackLoaded;
        public event EventHandler PlaybackStateChanged;
        public event EventHandler PlaybackEnded;
        public event EventHandler PlaybackLooped;
        public event EventHandler<List<PlaylistItem>> PlaylistLoaded;
        public event EventHandler<int> PlaylistIndexChanged;

        public AudioPlayerService()
        {
            Instance = this;
            RustCore.EnsureInitialized();

            RustCore.RegisterEventHandler("audio_status", payload =>
            {
                var d = RustCore.DeserializeJson<Dictionary<string, object>>(payload);
                string msg = d != null && d.TryGetValue("message", out var v) ? v?.ToString() : null;
                RustCore.PostToUi(() => StatusMessageChanged?.Invoke(this, msg));
            });

            RustCore.RegisterEventHandler("audio_title", payload =>
            {
                var d = RustCore.DeserializeJson<Dictionary<string, object>>(payload);
                string title = d != null && d.TryGetValue("title", out var v) ? v?.ToString() ?? "" : "";
                RustCore.PostToUi(() => TitleChanged?.Invoke(this, title));
            });

            RustCore.RegisterEventHandler("audio_author", payload =>
            {
                var d = RustCore.DeserializeJson<Dictionary<string, object>>(payload);
                string author = d != null && d.TryGetValue("author", out var v) ? v?.ToString() ?? "" : "";
                RustCore.PostToUi(() => AuthorChanged?.Invoke(this, author));
            });

            RustCore.RegisterEventHandler("audio_thumbnail", payload =>
            {
                var d = RustCore.DeserializeJson<Dictionary<string, object>>(payload);
                string url = d != null && d.TryGetValue("url", out var v) ? v?.ToString() ?? "" : "";
                RustCore.PostToUi(() => ThumbnailUrlReady?.Invoke(this, url));
            });

            RustCore.RegisterEventHandler("audio_track_loaded", payload =>
            {
                var d = RustCore.DeserializeJson<Dictionary<string, object>>(payload);
                if (d == null) return;
                long durMs = d.TryGetValue("durationMs", out var dm) && dm != null ? Convert.ToInt64(dm) : 0;
                var args = new TrackLoadedEventArgs
                {
                    VideoId = d.TryGetValue("videoId", out var vid) ? vid?.ToString() ?? "" : "",
                    Title = d.TryGetValue("title", out var t) ? t?.ToString() ?? "" : "",
                    Author = d.TryGetValue("author", out var a) ? a?.ToString() ?? "" : "",
                    Duration = TimeSpan.FromMilliseconds(Math.Max(0, durMs))
                };
                RustCore.PostToUi(() => TrackLoaded?.Invoke(this, args));
            });

            RustCore.RegisterEventHandler("audio_state_changed", _ =>
            {
                RustCore.PostToUi(() =>
                {
                    try
                    {
                        Process.GetCurrentProcess().PriorityClass = IsPlaying ? ProcessPriorityClass.AboveNormal : ProcessPriorityClass.Normal;
                    }
                    catch { }
                    PlaybackStateChanged?.Invoke(this, EventArgs.Empty);
                });
            });

            RustCore.RegisterEventHandler("audio_playback_ended", _ =>
            {
                RustCore.PostToUi(() =>
                {
                    PlaybackStateChanged?.Invoke(this, EventArgs.Empty);
                    PlaybackEnded?.Invoke(this, EventArgs.Empty);
                });
            });

            RustCore.RegisterEventHandler("audio_playback_looped", _ =>
            {
                RustCore.PostToUi(() => PlaybackLooped?.Invoke(this, EventArgs.Empty));
            });

            RustCore.RegisterEventHandler("audio_playlist_loaded", payload =>
            {
                var list = RustCore.DeserializeJson<List<PlaylistItem>>(payload) ?? new List<PlaylistItem>();
                RustCore.PostToUi(() => PlaylistLoaded?.Invoke(this, list));
            });

            RustCore.RegisterEventHandler("audio_playlist_index", payload =>
            {
                var d = RustCore.DeserializeJson<Dictionary<string, object>>(payload);
                int idx = d != null && d.TryGetValue("index", out var v) && v != null ? Convert.ToInt32(v) : -1;
                RustCore.PostToUi(() => PlaylistIndexChanged?.Invoke(this, idx));
            });
        }

        private static RustPlayerSnapshot Snap()
        {
            RustCore.EnsureInitialized();
            string json = RustCore.ConsumeUtf8(RustCore.kahoii_player_snapshot_json());
            return RustCore.DeserializeJson<RustPlayerSnapshot>(json) ?? new RustPlayerSnapshot();
        }

        public static string CleanDisplayTitle(string title)
        {
            RustCore.EnsureInitialized();
            return RustCore.ConsumeUtf8(RustCore.kahoii_player_clean_display_title(RustCore.ToUtf8(title ?? ""))) ?? string.Empty;
        }

        public static string CleanAuthor(string author)
        {
            RustCore.EnsureInitialized();
            return RustCore.ConsumeUtf8(RustCore.kahoii_player_clean_author(RustCore.ToUtf8(author ?? ""))) ?? string.Empty;
        }

        public static string ExtractAuthorFromTitle(string title) => string.Empty;

        public static string FindYtDlp()
        {
            RustCore.EnsureInitialized();
            return RustCore.ConsumeUtf8(RustCore.kahoii_player_find_yt_dlp());
        }

        public static string ExtractVideoId(string url)
        {
            RustCore.EnsureInitialized();
            return RustCore.ConsumeUtf8(RustCore.kahoii_player_extract_video_id(RustCore.ToUtf8(url ?? "")));
        }

        public static string ExtractListId(string url)
        {
            RustCore.EnsureInitialized();
            return RustCore.ConsumeUtf8(RustCore.kahoii_player_extract_list_id(RustCore.ToUtf8(url ?? "")));
        }

        public bool IsDownloadingOrPreloading => Snap().IsDownloadingOrPreloading;
        public bool HasTrack => Snap().HasTrack;
        public bool IsPlaying => Snap().IsPlaying;
        public bool IsLoading => Snap().IsLoading;
        public string CurrentTitle => Snap().CurrentTitle ?? string.Empty;
        public string CurrentAuthor => Snap().CurrentAuthor ?? string.Empty;
        public string CurrentVideoId => Snap().CurrentVideoId ?? string.Empty;
        public string CurrentPlaylistId => Snap().CurrentPlaylistId ?? string.Empty;
        public string CurrentPlaylistTitle { get => Snap().CurrentPlaylistTitle ?? string.Empty; set { } }
        public int CurrentPlaylistIndex => Snap().CurrentPlaylistIndex;
        public bool HasPlaylist => Snap().HasPlaylist;
        public bool HasSessionPlaylist => Snap().HasSessionPlaylist;
        public bool CanPlayNext => Snap().CanPlayNext;
        public bool CanPlayPrevious => Snap().CanPlayPrevious;
        public bool IsPlayingFromHistory { get => Snap().IsPlayingFromHistory; set { } }
        public ActiveQueueSource CurrentQueueSource { get => (ActiveQueueSource)Snap().QueueSource; set { } }

        public float Volume
        {
            get => Snap().Volume;
            set
            {
                RustCore.EnsureInitialized();
                RustCore.kahoii_player_set_volume(value);
            }
        }

        public LoopMode LoopMode
        {
            get => (LoopMode)Snap().LoopMode;
            set
            {
                RustCore.EnsureInitialized();
                RustCore.kahoii_player_set_loop_mode((int)value);
            }
        }

        public bool IsLooping
        {
            get => LoopMode != LoopMode.Off;
            set => LoopMode = value ? LoopMode.All : LoopMode.Off;
        }

        public TimeSpan TotalDuration => TimeSpan.FromMilliseconds(Math.Max(0, Snap().DurationMs));
        public float Progress => Snap().Progress;

        public TimeSpan Position
        {
            get => TimeSpan.FromMilliseconds(Math.Max(0, Snap().PositionMs));
            set
            {
                RustCore.EnsureInitialized();
                RustCore.kahoii_player_seek_ms((long)Math.Max(0, value.TotalMilliseconds));
            }
        }

        public List<PlaylistItem> Playlist
        {
            get
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_player_get_playlist_json());
                return RustCore.DeserializeJson<List<PlaylistItem>>(json) ?? new List<PlaylistItem>();
            }
        }

        public List<PlaylistItem> SessionPlaylist
        {
            get
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_player_get_session_playlist_json());
                return RustCore.DeserializeJson<List<PlaylistItem>>(json) ?? new List<PlaylistItem>();
            }
        }

        public HashSet<string> GetProtectedTrackIdSet()
        {
            var set = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            var s = Snap();
            if (!string.IsNullOrEmpty(s.CurrentVideoId)) set.Add(s.CurrentVideoId);
            foreach (var it in SessionPlaylist) if (!string.IsNullOrEmpty(it.Id)) set.Add(it.Id);
            foreach (var it in Playlist) if (!string.IsNullOrEmpty(it.Id)) set.Add(it.Id);
            return set;
        }

        public void CleanUnusedTempAudio(string currentActiveFile = null)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_player_clean_unused_temp(RustCore.ToUtf8(currentActiveFile));
        }

        public void MaintainCache(string currentActiveFile = null)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_player_maintain_cache(RustCore.ToUtf8(currentActiveFile));
        }

        public void CleanOldCache(string keepFile = null) => MaintainCache(keepFile);
        public void ClearAudioCache() => CleanUnusedTempAudio();

        public void Play() { RustCore.EnsureInitialized(); RustCore.kahoii_player_play(); }
        public void Pause() { RustCore.EnsureInitialized(); RustCore.kahoii_player_pause(); }
        public void TogglePlayPause() { RustCore.EnsureInitialized(); RustCore.kahoii_player_toggle_play_pause(); }
        public void StopAndClear() { RustCore.EnsureInitialized(); RustCore.kahoii_player_stop_and_clear(); }
        public void SeekNormalized(float progress) { RustCore.EnsureInitialized(); RustCore.kahoii_player_seek_normalized(progress); }
        public void PlayNext(bool debounce = true) { RustCore.EnsureInitialized(); RustCore.kahoii_player_play_next(debounce ? 1 : 0); }
        public void PlayRandomNext(bool debounce = true) { RustCore.EnsureInitialized(); RustCore.kahoii_player_play_random_next(debounce ? 1 : 0); }
        public void PlayPrevious(bool debounce = true) { RustCore.EnsureInitialized(); RustCore.kahoii_player_play_previous(debounce ? 1 : 0); }
        public void PlayTrackAtIndex(int index, bool debounce = true) { RustCore.EnsureInitialized(); RustCore.kahoii_player_play_track_at_index(index, debounce ? 1 : 0); }
        public void ClearPlaylist() { RustCore.EnsureInitialized(); RustCore.kahoii_player_clear_playlist(); }
        public void RetainOnlyCurrentTrack() { RustCore.EnsureInitialized(); RustCore.kahoii_player_retain_only_current(); }
        public void RestoreSessionPlaylist(int index = 0) { RustCore.EnsureInitialized(); RustCore.kahoii_player_restore_session_playlist(index); }
        public void RemoveFromPlaylist(int index) { RustCore.EnsureInitialized(); RustCore.kahoii_player_remove_from_playlist(index); }
        public void RemoveTrackById(string trackId) { RustCore.EnsureInitialized(); RustCore.kahoii_player_remove_track_by_id(RustCore.ToUtf8(trackId ?? "")); }
        public void NotifyDeviceChanged() { RustCore.EnsureInitialized(); RustCore.kahoii_player_notify_device_changed(); }

        public void RaiseStatus(string message) => RustCore.PostToUi(() => StatusMessageChanged?.Invoke(this, message));

        public void LoadAndPlay(string input, bool preserveQueueSource = false)
        {
            if (string.IsNullOrWhiteSpace(input)) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_player_load_and_play(RustCore.ToUtf8(input), preserveQueueSource ? 1 : 0);
        }

        public void PlayList(List<PlaylistItem> items, int startIndex, ActiveQueueSource source, string playlistTitle = null, string playlistId = null, bool isFromHistory = false)
        {
            if (items == null || items.Count == 0) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_player_play_list_json(
                RustCore.ToUtf8(RustCore.SerializeJson(items)),
                startIndex,
                (int)source,
                RustCore.ToUtf8(playlistTitle),
                RustCore.ToUtf8(playlistId),
                isFromHistory ? 1 : 0);
        }

        public void PlayHistory(List<PlaylistItem> historyItems, int startIndex = 0)
            => PlayList(historyItems, startIndex, ActiveQueueSource.History, "Lịch sử nghe", null, isFromHistory: true);

        public void PlaySavedTracks(List<PlaylistItem> savedItems, int startIndex = 0)
            => PlayList(savedItems, startIndex, ActiveQueueSource.Saved, "Đã tải");

        public void PlayFavorites(List<PlaylistItem> favoriteItems, int startIndex = 0)
            => PlayList(favoriteItems, startIndex, ActiveQueueSource.Favorites, "Yêu thích");

        public void PlayCollection(List<PlaylistItem> items, int startIndex, string playlistTitle, string playlistId)
            => PlayList(items, startIndex, ActiveQueueSource.Collection, playlistTitle, playlistId);

        public void SetPlaylist(List<PlaylistItem> items, int initialIndex = 0, string playlistTitle = null, string playlistId = null)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_player_set_playlist_json(
                RustCore.ToUtf8(RustCore.SerializeJson(items ?? new List<PlaylistItem>())),
                initialIndex,
                RustCore.ToUtf8(playlistTitle),
                RustCore.ToUtf8(playlistId));
        }

        public void AddToPlaylist(PlaylistItem item)
        {
            if (item == null || string.IsNullOrWhiteSpace(item.Id)) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_player_add_to_playlist_json(RustCore.ToUtf8(RustCore.SerializeJson(item)));
        }

        public void AddTrackToQueue(PlaylistItem item) => AddToPlaylist(item);

        public void EnqueueAndPlayTrack(string videoId, string title = null, string author = null, int durationSeconds = 0, string customUrl = null)
        {
            if (string.IsNullOrEmpty(videoId)) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_player_enqueue_and_play(
                RustCore.ToUtf8(videoId),
                RustCore.ToUtf8(title),
                RustCore.ToUtf8(author),
                durationSeconds,
                RustCore.ToUtf8(customUrl));
        }

        public void EnqueueTrackList(string[] videoIds, string currentVideoId = null, string currentTrackTitle = null, string currentTrackAuthor = null, int currentTrackDur = 0, string playlistTitle = null)
        {
            if (videoIds == null || videoIds.Length == 0) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_player_enqueue_track_list_json(
                RustCore.ToUtf8(RustCore.SerializeJson(videoIds)),
                RustCore.ToUtf8(currentVideoId),
                RustCore.ToUtf8(currentTrackTitle),
                RustCore.ToUtf8(currentTrackAuthor),
                currentTrackDur,
                RustCore.ToUtf8(playlistTitle));
        }

        public void LoadPlaylistQueueOnly(string playlistUrl)
        {
            if (string.IsNullOrWhiteSpace(playlistUrl)) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_player_load_playlist_queue_only(RustCore.ToUtf8(playlistUrl));
        }

        public void LoadSingleTrackQueueOnly(string videoId, string url)
        {
            if (string.IsNullOrWhiteSpace(videoId)) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_player_load_single_track_queue_only(RustCore.ToUtf8(videoId));
        }

        public void ResolveMissingTrackDurationsAsync(string listId, string playlistUrl = null)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_player_resolve_missing_durations(RustCore.ToUtf8(listId), RustCore.ToUtf8(playlistUrl));
        }

        public void LoadPlaylistAsync(string playlistUrl, string currentVideoId = null, bool playFirstIfNoVideo = false)
        {
            if (string.IsNullOrWhiteSpace(playlistUrl)) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_player_load_playlist_async(
                RustCore.ToUtf8(playlistUrl),
                RustCore.ToUtf8(currentVideoId),
                playFirstIfNoVideo ? 1 : 0);
        }

        public void Dispose()
        {
            StopAndClear();
        }

        public async System.Threading.Tasks.Task StartYtmRadioAsync(string videoId)
        {
            if (string.IsNullOrWhiteSpace(videoId)) return;
            RaiseStatus("Đang tạo Radio YouTube Music...");
            var items = await YtmSyncService.GetRadioQueueAsync(videoId);
            if (items != null && items.Count > 0)
            {
                PlayList(items, 0, ActiveQueueSource.Playlist, "YouTube Music Radio");
            }
            else
            {
                RaiseStatus("Không tìm được danh sách Radio tương tự.");
            }
        }
    }
}
