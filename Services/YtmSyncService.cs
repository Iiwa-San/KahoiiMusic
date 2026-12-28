using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using KahoiiMusic.Models;

namespace KahoiiMusic.Services
{
    public class YtmStatus
    {
        public bool isConnected { get; set; }
        public bool isSyncing { get; set; }
        public string accountName { get; set; }
        public string accountEmail { get; set; }
        public string lastSyncIso { get; set; }
        public int likedCount { get; set; }
        public int playlistCount { get; set; }
        public string message { get; set; }
        public int bridgePort { get; set; }
    }

    public class YtmConnectResult
    {
        public bool success { get; set; }
        public string error { get; set; }
        public YtmStatus status { get; set; }
    }

    public static class YtmSyncService
    {
        public static event EventHandler<YtmStatus> StatusChanged;
        public static event EventHandler LibrarySynced;

        static YtmSyncService()
        {
            RustCore.RegisterEventHandler("ytm_status_changed", payload =>
            {
                var st = RustCore.DeserializeJson<YtmStatus>(payload) ?? GetStatus();
                RustCore.PostToUi(() => StatusChanged?.Invoke(null, st));
            });

            RustCore.RegisterEventHandler("ytm_library_synced", _ =>
            {
                RustCore.PostToUi(() => LibrarySynced?.Invoke(null, EventArgs.Empty));
            });
        }

        public static YtmStatus GetStatus()
        {
            RustCore.EnsureInitialized();
            string json = RustCore.ConsumeUtf8(RustCore.kahoii_ytm_status_json());
            return RustCore.DeserializeJson<YtmStatus>(json) ?? new YtmStatus();
        }

        public static Task<YtmConnectResult> ConnectWithCookieAsync(string cookieHeader, string authUser = "0")
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_ytm_connect_cookie_json(
                    RustCore.ToUtf8(cookieHeader ?? ""),
                    RustCore.ToUtf8(authUser ?? "0")));
                return RustCore.DeserializeJson<YtmConnectResult>(json) ?? new YtmConnectResult { success = false, error = "Lỗi kết nối" };
            });
        }

        public static void Disconnect()
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_ytm_disconnect();
        }

        public static void SyncNow()
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_ytm_sync_now();
        }

        public static Task<List<PlaylistItem>> GetRadioQueueAsync(string videoId)
        {
            return Task.Run(() =>
            {
                if (string.IsNullOrWhiteSpace(videoId)) return new List<PlaylistItem>();
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_yt_radio_json(RustCore.ToUtf8(videoId)));
                return RustCore.DeserializeJson<List<PlaylistItem>>(json) ?? new List<PlaylistItem>();
            });
        }
    }
}
