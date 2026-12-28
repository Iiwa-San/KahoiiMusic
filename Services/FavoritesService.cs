using System;
using System.Collections.Generic;
using KahoiiMusic.Models;

namespace KahoiiMusic.Services
{
    public static class FavoritesService
    {
        public static event EventHandler FavoritesChanged;

        static FavoritesService()
        {
            RustCore.RegisterEventHandler("favorites_changed", _ =>
            {
                RustCore.PostToUi(() => FavoritesChanged?.Invoke(null, EventArgs.Empty));
            });
        }

        public static int Count => GetFavorites().Count;

        public static List<PlaylistItem> GetFavorites()
        {
            RustCore.EnsureInitialized();
            string json = RustCore.ConsumeUtf8(RustCore.kahoii_favorites_get_json());
            return RustCore.DeserializeJson<List<PlaylistItem>>(json) ?? new List<PlaylistItem>();
        }

        public static bool IsFavorite(string id)
        {
            if (string.IsNullOrWhiteSpace(id)) return false;
            RustCore.EnsureInitialized();
            return RustCore.kahoii_favorites_is_favorite(RustCore.ToUtf8(id)) != 0;
        }

        public static bool ToggleFavorite(PlaylistItem item)
        {
            if (item == null || string.IsNullOrWhiteSpace(item.Id)) return false;
            RustCore.EnsureInitialized();
            return RustCore.kahoii_favorites_toggle_json(RustCore.ToUtf8(RustCore.SerializeJson(item))) != 0;
        }

        public static void AddTrack(PlaylistItem item)
        {
            if (item == null || string.IsNullOrWhiteSpace(item.Id)) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_favorites_add_json(RustCore.ToUtf8(RustCore.SerializeJson(item)));
        }

        public static void RemoveFavorite(string id)
        {
            if (string.IsNullOrWhiteSpace(id)) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_favorites_remove(RustCore.ToUtf8(id));
        }

        public static void ClearFavorites()
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_favorites_clear();
        }

        public static void MergeFavorites(List<PlaylistItem> cloudFavorites)
        {
            if (cloudFavorites == null || cloudFavorites.Count == 0) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_favorites_merge_json(RustCore.ToUtf8(RustCore.SerializeJson(cloudFavorites)));
        }

        public static void ReloadFromFile()
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_favorites_reload();
        }
    }
}
