using System;
using System.Drawing;
using System.IO;
using System.Threading.Tasks;

namespace KahoiiMusic.Services
{
    public class FirebaseUserInfo
    {
        public string localId { get; set; }
        public string email { get; set; }
        public string idToken { get; set; }
        public string refreshToken { get; set; }
        public long expiryTimestamp { get; set; }
        public bool rememberMe { get; set; } = true;
        public string avatarBase64 { get; set; }
    }

    internal class RustAuthActionResult
    {
        public bool success { get; set; }
        public string message { get; set; }
        public FirebaseUserInfo user { get; set; }
    }

    public class FirebaseAuthService
    {
        private static readonly Lazy<FirebaseAuthService> _instance =
            new Lazy<FirebaseAuthService>(() => new FirebaseAuthService());
        public static FirebaseAuthService Instance => _instance.Value;

        private readonly object _avatarLock = new object();
        public Image UserAvatar { get; private set; }
        public event EventHandler AuthStateChanged;
        public event EventHandler AvatarChanged;

        public static string AvatarFilePath => Path.Combine(AppPaths.SavedDir, "avatar.png");

        public FirebaseUserInfo CurrentUser
        {
            get
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_auth_current_user_json());
                return RustCore.DeserializeJson<FirebaseUserInfo>(json);
            }
        }

        public bool IsLoggedIn
        {
            get
            {
                RustCore.EnsureInitialized();
                return RustCore.kahoii_auth_is_logged_in() != 0;
            }
        }

        public static Bitmap SafeLoadBitmapFromBytes(byte[] bytes)
        {
            if (bytes == null || bytes.Length == 0) return null;
            try
            {
                using (var ms = new MemoryStream(bytes))
                using (var raw = Image.FromStream(ms))
                {
                    Bitmap copy = new Bitmap(raw.Width, raw.Height, System.Drawing.Imaging.PixelFormat.Format32bppArgb);
                    using (Graphics g = Graphics.FromImage(copy))
                    {
                        g.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.HighQuality;
                        g.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
                        g.PixelOffsetMode = System.Drawing.Drawing2D.PixelOffsetMode.HighQuality;
                        g.DrawImage(raw, 0, 0, raw.Width, raw.Height);
                    }
                    return copy;
                }
            }
            catch { return null; }
        }

        private FirebaseAuthService()
        {
            RustCore.EnsureInitialized();
            ReloadAvatarFromRust();
            RustCore.RegisterEventHandler("auth_state_changed", _ =>
            {
                ReloadAvatarFromRust();
                RustCore.PostToUi(() => AuthStateChanged?.Invoke(this, EventArgs.Empty));
            });
            RustCore.RegisterEventHandler("avatar_changed", _ =>
            {
                ReloadAvatarFromRust();
                RustCore.PostToUi(() => AvatarChanged?.Invoke(this, EventArgs.Empty));
            });
        }

        private void ReloadAvatarFromRust()
        {
            try
            {
                string b64 = RustCore.ConsumeUtf8(RustCore.kahoii_auth_get_avatar_base64());
                Bitmap bmp = null;
                if (!string.IsNullOrWhiteSpace(b64))
                {
                    bmp = SafeLoadBitmapFromBytes(Convert.FromBase64String(b64));
                }
                lock (_avatarLock)
                {
                    UserAvatar?.Dispose();
                    UserAvatar = bmp;
                }
            }
            catch
            {
                lock (_avatarLock) { UserAvatar = null; }
            }
        }

        public Task<Tuple<bool, string>> SignUpAsync(string email, string password, bool rememberMe = true)
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_auth_sign_up_json(
                    RustCore.ToUtf8(email ?? ""),
                    RustCore.ToUtf8(password ?? ""),
                    rememberMe ? 1 : 0));
                var r = RustCore.DeserializeJson<RustAuthActionResult>(json);
                return r != null ? Tuple.Create(r.success, r.message ?? "") : Tuple.Create(false, "Lỗi xác thực.");
            });
        }

        public Task<Tuple<bool, string>> SignInAsync(string email, string password, bool rememberMe = true)
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_auth_sign_in_json(
                    RustCore.ToUtf8(email ?? ""),
                    RustCore.ToUtf8(password ?? ""),
                    rememberMe ? 1 : 0));
                var r = RustCore.DeserializeJson<RustAuthActionResult>(json);
                return r != null ? Tuple.Create(r.success, r.message ?? "") : Tuple.Create(false, "Lỗi đăng nhập.");
            });
        }

        public Task<Tuple<bool, string>> SendPasswordResetEmailAsync(string email)
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_auth_reset_password_json(RustCore.ToUtf8(email ?? "")));
                var r = RustCore.DeserializeJson<RustAuthActionResult>(json);
                return r != null ? Tuple.Create(r.success, r.message ?? "") : Tuple.Create(false, "Lỗi gửi email.");
            });
        }

        public Task<Tuple<bool, string>> SignInWithRefreshTokenAsync(string refreshToken, string emailHint = null)
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_auth_sign_in_refresh_token_json(
                    RustCore.ToUtf8(refreshToken ?? ""),
                    RustCore.ToUtf8(emailHint)));
                var r = RustCore.DeserializeJson<RustAuthActionResult>(json);
                return r != null ? Tuple.Create(r.success, r.message ?? "") : Tuple.Create(false, "Lỗi đăng nhập nhanh.");
            });
        }

        public Task<string> GetValidTokenAsync()
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                return RustCore.ConsumeUtf8(RustCore.kahoii_auth_get_valid_token());
            });
        }

        public Task<bool> RefreshTokenAsync()
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                return RustCore.kahoii_auth_refresh_token() != 0;
            });
        }

        public void ClearUserDataExceptPlayingTrack(string exceptVideoId = null)
        {
            SavedTracksService.Instance.ClearAllSaved(exceptVideoId);
            HistoryService.ClearHistory(exceptVideoId);
            PlaylistCollectionService.Instance.ClearAllPlaylists();
        }

        public Task<bool> SaveAndUploadAvatarAsync(Image avatar)
        {
            if (avatar == null) return Task.FromResult(false);
            byte[] bytes;
            using (var ms = new MemoryStream())
            {
                avatar.Save(ms, System.Drawing.Imaging.ImageFormat.Png);
                bytes = ms.ToArray();
            }
            string b64 = Convert.ToBase64String(bytes);
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                return RustCore.kahoii_auth_save_avatar_base64(RustCore.ToUtf8(b64)) != 0;
            });
        }

        public void SignOut(string exceptVideoId = null)
        {
            RustCore.EnsureInitialized();
            RustCore.kahoii_auth_sign_out(RustCore.ToUtf8(exceptVideoId));
        }
    }
}
