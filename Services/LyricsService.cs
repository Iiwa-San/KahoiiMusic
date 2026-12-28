using System;
using System.Collections.Generic;
using System.Threading.Tasks;

namespace KahoiiMusic.Services
{
    public class LyricLine
    {
        public TimeSpan Timestamp { get; set; }
        public string Text { get; set; }
        public string RomanizedText { get; set; }

        public LyricLine() { }

        public LyricLine(TimeSpan timestamp, string text, string romanizedText = null)
        {
            Timestamp = timestamp;
            Text = text ?? string.Empty;
            RomanizedText = romanizedText;
        }
    }

    public class LyricsData
    {
        public string VideoId { get; set; }
        public string Title { get; set; }
        public string Artist { get; set; }
        public bool HasLyrics { get; set; }
        public bool IsSynced { get; set; }
        public string DetectedLanguage { get; set; }
        public List<LyricLine> Lines { get; set; } = new List<LyricLine>();
        public string PlainText { get; set; }

        public bool HasRomanization => Lines != null && Lines.Exists(l => !string.IsNullOrEmpty(l.RomanizedText));

        public static LyricsData Empty(string videoId = "") => new LyricsData
        {
            VideoId = videoId ?? string.Empty,
            HasLyrics = false,
            IsSynced = false,
            Lines = new List<LyricLine>(),
            PlainText = string.Empty
        };
    }

    internal class RustLyricLineDto
    {
        public long TimestampMs { get; set; }
        public string Text { get; set; }
        public string RomanizedText { get; set; }
    }

    internal class RustLyricsDataDto
    {
        public string VideoId { get; set; }
        public string Title { get; set; }
        public string Artist { get; set; }
        public bool HasLyrics { get; set; }
        public bool IsSynced { get; set; }
        public string DetectedLanguage { get; set; }
        public List<RustLyricLineDto> Lines { get; set; }
        public string PlainText { get; set; }
    }

    public class LyricsService
    {
        private static readonly Lazy<LyricsService> _instance = new Lazy<LyricsService>(() => new LyricsService());
        public static LyricsService Instance => _instance.Value;

        private LyricsService()
        {
            RustCore.RegisterEventHandler("lyrics_updated", payload =>
            {
                var dict = RustCore.DeserializeJson<Dictionary<string, object>>(payload);
                if (dict != null && dict.TryGetValue("videoId", out var vidObj) && vidObj is string vid)
                {
                    RustCore.PostToUi(() => Form1.Instance?.NotifyLyricsUpdated(vid));
                }
            });
        }

        private static LyricsData MapFromDto(RustLyricsDataDto dto, string fallbackVid)
        {
            if (dto == null) return LyricsData.Empty(fallbackVid);
            var lines = new List<LyricLine>();
            if (dto.Lines != null)
            {
                foreach (var l in dto.Lines)
                {
                    lines.Add(new LyricLine(TimeSpan.FromMilliseconds(l.TimestampMs), l.Text, l.RomanizedText));
                }
            }
            return new LyricsData
            {
                VideoId = dto.VideoId ?? fallbackVid ?? string.Empty,
                Title = dto.Title ?? string.Empty,
                Artist = dto.Artist ?? string.Empty,
                HasLyrics = dto.HasLyrics,
                IsSynced = dto.IsSynced,
                DetectedLanguage = dto.DetectedLanguage,
                Lines = lines,
                PlainText = dto.PlainText ?? string.Empty
            };
        }

        public void PurgeDiskCache(string videoId)
        {
            if (string.IsNullOrWhiteSpace(videoId)) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_lyrics_purge_cache(RustCore.ToUtf8(videoId));
        }

        public Task<LyricsData> FetchLyricsAsync(string videoId, string title, string artist, int durationSeconds, bool forceRefresh = false)
        {
            return Task.Run(() =>
            {
                RustCore.EnsureInitialized();
                string json = RustCore.ConsumeUtf8(RustCore.kahoii_lyrics_fetch_json(
                    RustCore.ToUtf8(videoId ?? ""),
                    RustCore.ToUtf8(title ?? ""),
                    RustCore.ToUtf8(artist ?? ""),
                    durationSeconds,
                    forceRefresh ? 1 : 0));
                var data = RustCore.DeserializeJson<RustLyricsDataDto>(json);
                return MapFromDto(data, videoId);
            });
        }

        public void PrefetchLyricsAsync(string videoId, string title, string artist, int durationSeconds)
        {
            if (string.IsNullOrWhiteSpace(videoId)) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_lyrics_prefetch(
                RustCore.ToUtf8(videoId),
                RustCore.ToUtf8(title ?? ""),
                RustCore.ToUtf8(artist ?? ""),
                durationSeconds);
        }
    }
}
