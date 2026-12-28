using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using KahoiiMusic.Models;

namespace KahoiiMusic.Services
{
    public class CloudMusicPayload
    {
        public List<PlaylistItem> playlists { get; set; } = new List<PlaylistItem>();
        public List<PlaylistItem> savedTracks { get; set; } = new List<PlaylistItem>();
        public List<PlaylistItem> history { get; set; } = new List<PlaylistItem>();
        public List<string> deletedHistoryIds { get; set; } = new List<string>();
        public List<PlaylistItem> favorites { get; set; } = new List<PlaylistItem>();
        public List<UserPlaylist> collections { get; set; } = new List<UserPlaylist>();
        public string updatedAt { get; set; } = DateTime.UtcNow.ToString("o");
    }

    internal class RustSyncStatus
    {
        public bool isSyncing { get; set; }
        public string message { get; set; }
    }

    public class FirebaseSyncService
    {
        private static readonly Lazy<FirebaseSyncService> _instance =
            new Lazy<FirebaseSyncService>(() => new FirebaseSyncService());
        public static FirebaseSyncService Instance => _instance.Value;

        public bool IsSyncing { get; private set; }
        public string SyncStatusMessage { get; private set; } = "";

        public event EventHandler SyncStatusChanged;

        private FirebaseSyncService()
        {
            RustCore.RegisterEventHandler("sync_status_changed", payload =>
            {
                var st = RustCore.DeserializeJson<RustSyncStatus>(payload);
                if (st != null)
                {
                    IsSyncing = st.isSyncing;
                    SyncStatusMessage = st.message ?? "";
                }
                RustCore.PostToUi(() => SyncStatusChanged?.Invoke(this, EventArgs.Empty));
            });
        }

        public void InitializeAutoSync()
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_sync_init_auto();
        }

        public void RequestAutoUpload()
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_sync_request_upload();
        }

        public void FlushSyncOnExit()
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_sync_flush_on_exit();
        }

        public Task TriggerAutoFetchAsync(Action<int> onDownloadingMissingTracks = null)
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                RustCore.kahoii_sync_trigger_auto_fetch();
            });
        }

        public Task TriggerManualSyncAsync(Action<int> onDownloadingMissingTracks = null)
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                RustCore.kahoii_sync_trigger_manual();
            });
        }
    }
}
