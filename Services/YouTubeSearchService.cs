using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using KahoiiMusic.Models;

namespace KahoiiMusic.Services
{
    public class SearchResultBatch
    {
        public List<PlaylistItem> Items { get; set; } = new List<PlaylistItem>();
        public string NextContinuationToken { get; set; }
    }

    public class ArtistItem
    {
        public string Id { get; set; }
        public string Name { get; set; }
        public string Subscribers { get; set; }
        public string ThumbnailUrl { get; set; }
    }

    public class PlaylistSearchItem
    {
        public string Id { get; set; }
        public string Title { get; set; }
        public string Author { get; set; }
        public string TrackCountText { get; set; }
        public string ThumbnailUrl { get; set; }
    }

    public class StructuredSearchResult
    {
        public List<PlaylistItem> Tracks { get; set; } = new List<PlaylistItem>();
        public string NextContinuationToken { get; set; }
        public List<ArtistItem> Artists { get; set; } = new List<ArtistItem>();
        public List<PlaylistSearchItem> Playlists { get; set; } = new List<PlaylistSearchItem>();
    }

    public class ArtistProfileResult
    {
        public ArtistItem Artist { get; set; } = new ArtistItem();
        public List<PlaylistItem> Tracks { get; set; } = new List<PlaylistItem>();
        public List<PlaylistSearchItem> Playlists { get; set; } = new List<PlaylistSearchItem>();
    }

    public class DiscoveryFeedResult
    {
        public List<PlaylistItem> Trending { get; set; } = new List<PlaylistItem>();
        public List<PlaylistItem> NewReleases { get; set; } = new List<PlaylistItem>();
        public List<ArtistItem> Artists { get; set; } = new List<ArtistItem>();
        public List<PlaylistItem> Recommended { get; set; } = new List<PlaylistItem>();
    }

    public static class YouTubeSearchService
    {
        private static readonly ConcurrentDictionary<string, (PlaylistItem Item, Action Callback)> _pendingResolves =
            new ConcurrentDictionary<string, (PlaylistItem, Action)>(StringComparer.OrdinalIgnoreCase);

        static YouTubeSearchService()
        {
            RustCore.RegisterEventHandler("track_artist_resolved", payload =>
            {
                var dict = RustCore.DeserializeJson<Dictionary<string, object>>(payload);
                if (dict != null && dict.TryGetValue("videoId", out var vidObj) && vidObj is string vid)
                {
                    if (_pendingResolves.TryRemove(vid, out var entry))
                    {
                        string auth = dict.TryGetValue("author", out var aObj) ? aObj?.ToString() : null;
                        if (!string.IsNullOrWhiteSpace(auth)) entry.Item.Author = auth;
                        try { entry.Callback?.Invoke(); } catch { }
                    }
                }
            });
        }

        public static Task<SearchResultBatch> SearchBatchAsync(string query, string continuationToken = null, CancellationToken ct = default)
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_yt_search_batch_json(
                    RustCore.ToUtf8(query ?? ""),
                    RustCore.ToUtf8(continuationToken)));
                return RustCore.DeserializeJson<SearchResultBatch>(json) ?? new SearchResultBatch();
            }, ct);
        }

        public static async Task<List<PlaylistItem>> SearchAsync(string query, int maxResults = 20, CancellationToken ct = default)
        {
            var batch = await SearchBatchAsync(query, null, ct).ConfigureAwait(false);
            if (batch.Items.Count >= maxResults) return batch.Items.GetRange(0, maxResults);
            return batch.Items;
        }

        public static Task<StructuredSearchResult> SearchStructuredAsync(string query, CancellationToken ct = default)
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_yt_search_structured_json(RustCore.ToUtf8(query ?? "")));
                return RustCore.DeserializeJson<StructuredSearchResult>(json) ?? new StructuredSearchResult();
            }, ct);
        }

        public static Task<DiscoveryFeedResult> GetDiscoveryFeedAsync(bool forceRefresh = false, CancellationToken ct = default)
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_yt_discovery_feed_json());
                return RustCore.DeserializeJson<DiscoveryFeedResult>(json) ?? new DiscoveryFeedResult();
            }, ct);
        }

        public static Task<ArtistProfileResult> GetArtistProfileAsync(ArtistItem artist, CancellationToken ct = default)
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_yt_artist_profile_json(
                    RustCore.ToUtf8(RustCore.SerializeJson(artist ?? new ArtistItem()))));
                return RustCore.DeserializeJson<ArtistProfileResult>(json) ?? new ArtistProfileResult();
            }, ct);
        }

        public static string ExtractSmartArtistFromTitle(string title) => string.Empty;

        public static string GetCachedArtist(string videoId)
        {
            if (string.IsNullOrWhiteSpace(videoId)) return null;
            RustCore.EnsureInitialized();
            return RustCore.ConsumeUtf8(RustCore.kahoii_yt_get_cached_artist(RustCore.ToUtf8(videoId)));
        }

        public static void QueueResolveArtist(PlaylistItem item, Action onResolved)
        {
            if (item == null || string.IsNullOrWhiteSpace(item.Id)) return;
            RustCore.EnsureInitialized();
            string cached = GetCachedArtist(item.Id);
            if (!string.IsNullOrWhiteSpace(cached))
            {
                item.Author = cached;
                return;
            }
            _pendingResolves[item.Id] = (item, onResolved);
            RustCore.kahoii_yt_queue_resolve_artist(RustCore.ToUtf8(item.Id));
        }
    }
}
