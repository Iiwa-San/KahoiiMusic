using System;
using System.Collections.Generic;
using KahoiiMusic.Models;

namespace KahoiiMusic.Services
{
    public class PlaylistCollectionService
    {
        private static readonly Lazy<PlaylistCollectionService> _instance =
            new Lazy<PlaylistCollectionService>(() => new PlaylistCollectionService());
        public static PlaylistCollectionService Instance => _instance.Value;

        public event EventHandler PlaylistsChanged;

        private PlaylistCollectionService()
        {
            RustCore.RegisterEventHandler("playlists_changed", _ =>
            {
                RustCore.PostToUi(() => PlaylistsChanged?.Invoke(this, EventArgs.Empty));
            });
        }

        public List<UserPlaylist> GetPlaylists()
        {
            RustCore.EnsureInitialized();
            string json = RustCore.ConsumeUtf8(RustCore.kahoii_playlists_get_json());
            return RustCore.DeserializeJson<List<UserPlaylist>>(json) ?? new List<UserPlaylist>();
        }

        public UserPlaylist GetPlaylist(string id)
        {
            if (string.IsNullOrWhiteSpace(id)) return null;
            return GetPlaylists().Find(p => string.Equals(p.Id, id, StringComparison.OrdinalIgnoreCase));
        }

        public UserPlaylist CreatePlaylist(string name) => SavePlaylist(name, new List<PlaylistItem>());

        public UserPlaylist SavePlaylist(string name, List<PlaylistItem> items)
        {
            RustCore.EnsureInitialized();
            string json = RustCore.ConsumeUtf8(RustCore.kahoii_playlists_save_json(
                RustCore.ToUtf8(name ?? ""),
                RustCore.ToUtf8(RustCore.SerializeJson(items ?? new List<PlaylistItem>()))
            ));
            return RustCore.DeserializeJson<UserPlaylist>(json);
        }

        public void ClearAllPlaylists()
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_playlists_clear_all();
        }

        public bool DeletePlaylist(string id)
        {
            if (string.IsNullOrWhiteSpace(id)) return false;
            RustCore.EnsureInitialized();
            return RustCore.kahoii_playlists_delete(RustCore.ToUtf8(id)) != 0;
        }

        public bool RenamePlaylist(string id, string newName)
        {
            if (string.IsNullOrWhiteSpace(id) || string.IsNullOrWhiteSpace(newName)) return false;
            RustCore.EnsureInitialized();
            return RustCore.kahoii_playlists_rename(RustCore.ToUtf8(id), RustCore.ToUtf8(newName)) != 0;
        }

        public bool AddTrackToPlaylist(string playlistId, PlaylistItem item)
        {
            if (string.IsNullOrWhiteSpace(playlistId) || item == null || string.IsNullOrWhiteSpace(item.Id)) return false;
            RustCore.EnsureInitialized();
            return RustCore.kahoii_playlists_add_track_json(
                RustCore.ToUtf8(playlistId),
                RustCore.ToUtf8(RustCore.SerializeJson(item))
            ) != 0;
        }

        public void AddOrMergeCollection(UserPlaylist col)
        {
            if (col == null) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_playlists_add_or_merge_json(RustCore.ToUtf8(RustCore.SerializeJson(col)));
        }

        public bool RemoveTrackFromPlaylist(string playlistId, string videoId)
        {
            if (string.IsNullOrWhiteSpace(playlistId) || string.IsNullOrWhiteSpace(videoId)) return false;
            RustCore.EnsureInitialized();
            return RustCore.kahoii_playlists_remove_track(RustCore.ToUtf8(playlistId), RustCore.ToUtf8(videoId)) != 0;
        }
    }
}
