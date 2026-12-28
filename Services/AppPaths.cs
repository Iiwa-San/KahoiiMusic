using System;

namespace KahoiiMusic.Services
{
    internal class RustPathsInfo
    {
        public bool IsDev { get; set; }
        public string BaseDirectory { get; set; }
        public string DataRoot { get; set; }
        public string SavedDir { get; set; }
        public string SavedAudioDir { get; set; }
        public string SavedThumbDir { get; set; }
        public string SavedLyricsDir { get; set; }
        public string SavedJsonFile { get; set; }
        public string PlaylistsJsonFile { get; set; }
        public string FavoritesJsonFile { get; set; }
        public string TempDir { get; set; }
        public string TempAudioDir { get; set; }
        public string TempThumbDir { get; set; }
        public string TempLyricsDir { get; set; }
    }

    public static class AppPaths
    {
        private static RustPathsInfo Info
        {
            get
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_paths_json());
                return RustCore.DeserializeJson<RustPathsInfo>(json) ?? new RustPathsInfo();
            }
        }

        public static string BaseDirectory => Info.BaseDirectory ?? AppDomain.CurrentDomain.BaseDirectory;
        public static string DataRoot => Info.DataRoot;
        public static string SavedDir => Info.SavedDir;
        public static string SavedAudioDir => Info.SavedAudioDir;
        public static string SavedThumbDir => Info.SavedThumbDir;
        public static string SavedLyricsDir => Info.SavedLyricsDir;
        public static string SavedJsonFile => Info.SavedJsonFile;
        public static string PlaylistsJsonFile => Info.PlaylistsJsonFile;
        public static string FavoritesJsonFile => Info.FavoritesJsonFile;
        public static string TempDir => Info.TempDir;
        public static string TempAudioDir => Info.TempAudioDir;
        public static string TempThumbDir => Info.TempThumbDir;
        public static string TempLyricsDir => Info.TempLyricsDir;

        public static void EnsureDirectoriesExist()
        {
            RustCore.EnsureInitialized();
        }
    }
}
