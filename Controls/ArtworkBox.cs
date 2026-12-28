using KahoiiMusic.Services;
using System;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;
using System.Net;
using System.Threading;
using System.Windows.Forms;

namespace KahoiiMusic.Controls
{
    public class ArtworkBox : Control
    {
        private Image _image;
        private bool _isSpinning = false;
        private float _rotationAngle = 0f;
        private readonly System.Diagnostics.Stopwatch _stopwatch = new System.Diagnostics.Stopwatch();
        private const float DegreesPerSecond = 36f; // Exactly 10 seconds per revolution (smooth, natural, relaxing)
        private System.Windows.Forms.Timer _spinTimer;
        private ArtworkDisplayMode _displayMode = ArtworkDisplayMode.RoundedCard;
        public bool UseWebAppOverlay { get; set; } = false;
        public float CardCornerRadius { get; set; } = 14f;
        private ContextMenuStrip _contextMenu;
        private ToolStripMenuItem _miVinyl;
        private ToolStripMenuItem _miCard;
        private ToolTip _toolTip;
        private readonly float[] _spectrum = new float[32];
        private readonly float[] _spectrumPeaks = new float[32];
        private bool _visualizerEnabled = true;
        private bool _hasSpectrumEnergy = false;
        private Color _visAccent = Color.FromArgb(255, 45, 120);
        private Color _visSecondary = Color.FromArgb(168, 85, 247);

        public void SetVisualizerTheme(Color accent, Color secondary)
        {
            _visAccent = accent;
            _visSecondary = secondary;
            Invalidate();
        }

        public void SetVisualizerEnabled(bool enabled)
        {
            if (_visualizerEnabled != enabled)
            {
                _visualizerEnabled = enabled;
                if (!enabled)
                {
                    Array.Clear(_spectrum, 0, _spectrum.Length);
                    Array.Clear(_spectrumPeaks, 0, _spectrumPeaks.Length);
                    _hasSpectrumEnergy = false;
                }
                Invalidate();
            }
        }

        public void UpdateSpectrum(float[] values)
        {
            if (!_visualizerEnabled) return;
            bool anyEnergy = false;
            int n = Math.Min(_spectrum.Length, values != null ? values.Length : 0);
            for (int i = 0; i < _spectrum.Length; i++)
            {
                float target = (i < n) ? Math.Max(0f, Math.Min(1f, values[i])) : 0f;
                float next = target > _spectrum[i]
                    ? _spectrum[i] * 0.35f + target * 0.65f
                    : _spectrum[i] * 0.78f + target * 0.22f;
                if (next < 0.004f) next = 0f;
                _spectrum[i] = next;

                if (next >= _spectrumPeaks[i]) _spectrumPeaks[i] = next;
                else _spectrumPeaks[i] = Math.Max(0f, _spectrumPeaks[i] - 0.015f);

                if (next > 0.004f || _spectrumPeaks[i] > 0.004f) anyEnergy = true;
            }
            if (anyEnergy || _hasSpectrumEnergy)
            {
                _hasSpectrumEnergy = anyEnergy;
                Invalidate();
            }
        }

        public bool EnableModeToggleOnClick { get; set; } = true;
        public bool ShowBottomTimeText { get; set; } = true;

        public event EventHandler<Image> ArtworkChanged;

        public ArtworkBox()
        {
            SetStyle(ControlStyles.AllPaintingInWmPaint |
                     ControlStyles.UserPaint |
                     ControlStyles.OptimizedDoubleBuffer |
                     ControlStyles.ResizeRedraw |
                     ControlStyles.SupportsTransparentBackColor, true);

            BackColor = Color.Transparent;
            Size = new Size(164, 162);
            DoubleBuffered = true;
            Cursor = Cursors.Hand;

            try
            {
                _displayMode = HistoryService.ArtworkMode;
            }
            catch { }

            _spinTimer = new System.Windows.Forms.Timer();
            _spinTimer.Interval = 16; // ~60 FPS buttery smooth rotation
            _spinTimer.Tick += SpinTimer_Tick;

            InitializeContextMenu();
            UpdateToolTip();

            HistoryService.SettingsChanged += (s, e) =>
            {
                if (IsHandleCreated)
                {
                    try
                    {
                        BeginInvoke(new Action(() =>
                        {
                            DisplayMode = HistoryService.ArtworkMode;
                        }));
                    }
                    catch { }
                }
                else
                {
                    _displayMode = HistoryService.ArtworkMode;
                }
            };
        }

        [Category("Appearance")]
        public ArtworkDisplayMode DisplayMode
        {
            get => _displayMode;
            set
            {
                if (_displayMode != value)
                {
                    _displayMode = value;
                    UpdateContextMenuCheckedStates();
                    UpdateToolTip();
                    Invalidate();
                }
            }
        }

        public void SetDisplayMode(ArtworkDisplayMode mode)
        {
            DisplayMode = mode;
            try
            {
                HistoryService.ArtworkMode = mode;
            }
            catch { }
        }

        private void InitializeContextMenu()
        {
            _contextMenu = null;
            this.ContextMenuStrip = null;
        }

        private void UpdateContextMenuCheckedStates()
        {
        }

        private void UpdateToolTip()
        {
            if (_toolTip != null)
            {
                _toolTip.RemoveAll();
                _toolTip.Dispose();
                _toolTip = null;
            }
        }

        protected override void OnMouseDown(MouseEventArgs e)
        {
            base.OnMouseDown(e);
        }

        [Category("Behavior")]
        public bool IsSpinning
        {
            get { return _isSpinning; }
            set
            {
                if (_isSpinning != value)
                {
                    _isSpinning = value;
                    if (_isSpinning)
                    {
                        if (!_stopwatch.IsRunning) _stopwatch.Start();
                        _spinTimer.Start();
                    }
                    else
                    {
                        if (_stopwatch.IsRunning) _stopwatch.Stop();
                        _spinTimer.Stop();
                    }
                    Invalidate();
                }
            }
        }

        private string _timeText = string.Empty;

        [Category("Appearance")]
        public string TimeText
        {
            get { return _timeText; }
            set
            {
                string val = value ?? string.Empty;
                if (_timeText != val)
                {
                    _timeText = val;
                    // Invalidate when not spinning OR when in RoundedCard mode (since RoundedCard doesn't rotate via SpinTimer)
                    if (!_isSpinning || _displayMode == ArtworkDisplayMode.RoundedCard)
                    {
                        Invalidate();
                    }
                }
            }
        }

        [Category("Appearance")]
        public Image Image
        {
            get { return _image; }
            set
            {
                if (_image != value)
                {
                    if (_image != null)
                    {
                        try { _image.Dispose(); } catch { }
                    }
                    _image = value;
                    Invalidate();
                    ArtworkChanged?.Invoke(this, _image);
                }
            }
        }

        private void SpinTimer_Tick(object sender, EventArgs e)
        {
            if (_isSpinning && _displayMode == ArtworkDisplayMode.VinylRecord)
            {
                // Wall-clock continuous rotation: completely immune to timer jitter, drift or delays
                _rotationAngle = (float)((_stopwatch.Elapsed.TotalSeconds * DegreesPerSecond) % 360.0);
                Invalidate();
            }
        }

        public void LoadFromUrlAsync(string urlOrVideoId)
        {
            if (string.IsNullOrWhiteSpace(urlOrVideoId))
            {
                ClearImage();
                return;
            }

            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    // 1. Extract videoId
                    string videoId = null;
                    if (urlOrVideoId.Length == 11 && System.Text.RegularExpressions.Regex.IsMatch(urlOrVideoId, @"^[a-zA-Z0-9_-]{11}$"))
                    {
                        videoId = urlOrVideoId;
                    }
                    else
                    {
                        var m = System.Text.RegularExpressions.Regex.Match(urlOrVideoId, @"(?:vi\/|v=|youtu\.be\/|embed\/)([a-zA-Z0-9_-]{11})");
                        if (m.Success)
                        {
                            videoId = m.Groups[1].Value;
                        }
                    }

                    Bitmap resultThumb = null;

                    // 2. Check Saved/thumb/ (Highest priority: Instant offline playback)
                    if (!string.IsNullOrEmpty(videoId))
                    {
                        string savedThumb = Path.Combine(AppPaths.SavedThumbDir, videoId + ".jpg");
                        resultThumb = TryLoadArtworkFromFile(savedThumb);
                    }

                    // 3. Check KahoiiTemp/thumb/ (Cached thumbnails)
                    if (resultThumb == null && !string.IsNullOrEmpty(videoId))
                    {
                        string tempThumb = Path.Combine(AppPaths.TempThumbDir, videoId + ".jpg");
                        resultThumb = TryLoadArtworkFromFile(tempThumb);
                    }

                    // 4. Check if urlOrVideoId is an existing direct file path
                    if (resultThumb == null && File.Exists(urlOrVideoId))
                    {
                        resultThumb = TryLoadArtworkFromFile(urlOrVideoId);
                    }

                    // If successfully loaded from local disk, apply immediately! (0ms offline visual feedback)
                    if (resultThumb != null)
                    {
                        if (IsHandleCreated)
                        {
                            BeginInvoke(new Action(delegate { Image = resultThumb; }));
                        }
                        else
                        {
                            resultThumb.Dispose();
                        }
                        return;
                    }

                    // 5. If not found on disk, attempt online download from YouTube (prefer HD / maxres)
                    byte[] data = null;
                    if (!string.IsNullOrEmpty(videoId))
                    {
                        string[] candidateUrls = new string[]
                        {
                            string.Format("https://img.youtube.com/vi/{0}/maxresdefault.jpg", videoId),
                            string.Format("https://i.ytimg.com/vi/{0}/hq720.jpg", videoId),
                            string.Format("https://img.youtube.com/vi/{0}/sddefault.jpg", videoId),
                            string.Format("https://img.youtube.com/vi/{0}/hqdefault.jpg", videoId)
                        };

                        using (WebClient wc = new WebClient())
                        {
                            foreach (string u in candidateUrls)
                            {
                                try
                                {
                                    byte[] candidateData = wc.DownloadData(u);
                                    if (candidateData != null && candidateData.Length > 2000)
                                    {
                                        data = candidateData;
                                        break;
                                    }
                                }
                                catch { }
                            }
                        }
                    }
                    else if (!string.IsNullOrEmpty(urlOrVideoId) &&
                             (urlOrVideoId.StartsWith("http://", StringComparison.OrdinalIgnoreCase) ||
                              urlOrVideoId.StartsWith("https://", StringComparison.OrdinalIgnoreCase)))
                    {
                        try
                        {
                            using (WebClient wc = new WebClient())
                            {
                                data = wc.DownloadData(urlOrVideoId);
                            }
                        }
                        catch { }
                    }

                    if (data != null && data.Length > 200)
                    {
                        // Cache thumbnail in TempThumbDir for future offline plays
                        if (!string.IsNullOrEmpty(videoId))
                        {
                            try
                            {
                                string cacheFile = Path.Combine(AppPaths.TempThumbDir, videoId + ".jpg");
                                File.WriteAllBytes(cacheFile, data);
                            }
                            catch { }
                        }

                        using (MemoryStream ms = new MemoryStream(data))
                        using (Image loaded = Image.FromStream(ms))
                        {
                            resultThumb = CreateArtworkBitmap(loaded);
                        }

                        if (resultThumb != null)
                        {
                            if (IsHandleCreated)
                            {
                                BeginInvoke(new Action(delegate { Image = resultThumb; }));
                            }
                            else
                            {
                                resultThumb.Dispose();
                            }
                            return;
                        }
                    }

                    // If all failed (e.g. offline with no cached image), reset image so old track thumbnail does not linger
                    if (IsHandleCreated)
                    {
                        BeginInvoke(new Action(delegate { Image = null; }));
                    }
                }
                catch
                {
                    if (IsHandleCreated)
                    {
                        BeginInvoke(new Action(delegate { Image = null; }));
                    }
                }
            });
        }

        private Bitmap TryLoadArtworkFromFile(string filePath)
        {
            if (string.IsNullOrWhiteSpace(filePath) || !File.Exists(filePath)) return null;
            try
            {
                FileInfo fi = new FileInfo(filePath);
                if (fi.Length > 200)
                {
                    byte[] data = File.ReadAllBytes(filePath);
                    using (MemoryStream ms = new MemoryStream(data))
                    using (Image loaded = Image.FromStream(ms))
                    {
                        // Reject tiny micro thumbnails (< 200px or < 5000 bytes) so we don't display blurry thumbnails as full artwork
                        if (loaded.Width < 220 || loaded.Height < 150)
                        {
                            return null;
                        }
                        return CreateArtworkBitmap(loaded);
                    }
                }
            }
            catch { }
            return null;
        }

        /// <summary>
        /// Automatically detects and crops thick black borders (letterboxing/pillarboxing)
        /// commonly found on YouTube's 480x360 hqdefault.jpg and letterboxed music videos.
        /// </summary>
        private static Bitmap CropBlackBorders(Image rawImg)
        {
            if (rawImg == null) return null;
            Bitmap bmp = rawImg as Bitmap;
            bool disposeBmp = false;
            if (bmp == null)
            {
                bmp = new Bitmap(rawImg);
                disposeBmp = true;
            }

            try
            {
                int w = bmp.Width;
                int h = bmp.Height;
                if (w < 20 || h < 20) return new Bitmap(bmp);

                // Near-black threshold (covers true #000000 and slight compression noise #0a0a0a..#1c1c1c)
                int threshold = 28;

                // 1. Scan Top: up to 35% of image height
                int maxTop = (int)(h * 0.35f);
                int top = 0;
                int stepX = Math.Max(1, w / 25);

                for (int y = 0; y < maxTop; y++)
                {
                    int blackCount = 0;
                    int samples = 0;
                    for (int x = stepX / 2; x < w; x += stepX)
                    {
                        Color c = bmp.GetPixel(x, y);
                        if (c.R <= threshold && c.G <= threshold && c.B <= threshold)
                            blackCount++;
                        samples++;
                    }
                    if (samples > 0 && (float)blackCount / samples >= 0.90f)
                    {
                        top = y + 1;
                    }
                    else
                    {
                        break;
                    }
                }

                // 2. Scan Bottom: down to 65% of image height
                int minBottom = (int)(h * 0.65f);
                int bottom = h - 1;
                for (int y = h - 1; y >= minBottom; y--)
                {
                    int blackCount = 0;
                    int samples = 0;
                    for (int x = stepX / 2; x < w; x += stepX)
                    {
                        Color c = bmp.GetPixel(x, y);
                        if (c.R <= threshold && c.G <= threshold && c.B <= threshold)
                            blackCount++;
                        samples++;
                    }
                    if (samples > 0 && (float)blackCount / samples >= 0.90f)
                    {
                        bottom = y - 1;
                    }
                    else
                    {
                        break;
                    }
                }

                // 3. Scan Left: up to 30% of image width
                int maxLeft = (int)(w * 0.30f);
                int left = 0;
                int stepY = Math.Max(1, h / 25);

                for (int x = 0; x < maxLeft; x++)
                {
                    int blackCount = 0;
                    int samples = 0;
                    for (int y = top + (stepY / 2); y <= bottom; y += stepY)
                    {
                        Color c = bmp.GetPixel(x, y);
                        if (c.R <= threshold && c.G <= threshold && c.B <= threshold)
                            blackCount++;
                        samples++;
                    }
                    if (samples > 0 && (float)blackCount / samples >= 0.90f)
                    {
                        left = x + 1;
                    }
                    else
                    {
                        break;
                    }
                }

                // 4. Scan Right: down to 70% of image width
                int minRight = (int)(w * 0.70f);
                int right = w - 1;
                for (int x = w - 1; x >= minRight; x--)
                {
                    int blackCount = 0;
                    int samples = 0;
                    for (int y = top + (stepY / 2); y <= bottom; y += stepY)
                    {
                        Color c = bmp.GetPixel(x, y);
                        if (c.R <= threshold && c.G <= threshold && c.B <= threshold)
                            blackCount++;
                        samples++;
                    }
                    if (samples > 0 && (float)blackCount / samples >= 0.90f)
                    {
                        right = x - 1;
                    }
                    else
                    {
                        break;
                    }
                }

                int cropW = right - left + 1;
                int cropH = bottom - top + 1;

                if (cropW >= 20 && cropH >= 20 && (top > 0 || bottom < h - 1 || left > 0 || right < w - 1))
                {
                    Rectangle srcRect = new Rectangle(left, top, cropW, cropH);
                    Bitmap cropped = new Bitmap(cropW, cropH, PixelFormat.Format32bppPArgb);
                    using (Graphics g = Graphics.FromImage(cropped))
                    {
                        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                        g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                        g.SmoothingMode = SmoothingMode.AntiAlias;
                        g.DrawImage(bmp, new Rectangle(0, 0, cropW, cropH), srcRect, GraphicsUnit.Pixel);
                    }
                    return cropped;
                }

                return new Bitmap(bmp);
            }
            catch
            {
                return new Bitmap(bmp);
            }
            finally
            {
                if (disposeBmp) bmp.Dispose();
            }
        }

        private Bitmap CreateArtworkBitmap(Image loaded)
        {
            if (loaded == null) return null;
            try
            {
                using (Bitmap cleaned = CropBlackBorders(loaded))
                {
                    if (cleaned == null) return null;

                    int thumbDim = 512;
                    Bitmap thumb = new Bitmap(thumbDim, thumbDim, PixelFormat.Format32bppPArgb);
                    using (Graphics g = Graphics.FromImage(thumb))
                    {
                        g.SmoothingMode = SmoothingMode.AntiAlias;
                        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                        g.PixelOffsetMode = PixelOffsetMode.HighQuality;

                        int cropSize = Math.Min(cleaned.Width, cleaned.Height);
                        int srcX = (cleaned.Width - cropSize) / 2;
                        int srcY = (cleaned.Height - cropSize) / 2;
                        Rectangle srcRect = new Rectangle(srcX, srcY, cropSize, cropSize);
                        Rectangle destRect = new Rectangle(0, 0, thumbDim, thumbDim);

                        g.DrawImage(cleaned, destRect, srcRect, GraphicsUnit.Pixel);
                    }
                    return thumb;
                }
            }
            catch
            {
                return null;
            }
        }

        public void ClearImage()
        {
            IsSpinning = false;
            _stopwatch.Reset();
            _rotationAngle = 0f;
            _timeText = string.Empty;
            if (_image != null)
            {
                try { _image.Dispose(); } catch { }
                _image = null;
                ArtworkChanged?.Invoke(this, null);
            }
            Invalidate();
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing)
            {
                if (_stopwatch.IsRunning)
                {
                    _stopwatch.Stop();
                }
                if (_spinTimer != null)
                {
                    _spinTimer.Stop();
                    _spinTimer.Dispose();
                    _spinTimer = null;
                }
                if (_image != null)
                {
                    try { _image.Dispose(); } catch { }
                    _image = null;
                }
            }
            base.Dispose(disposing);
        }

        public Rectangle GetThumbnailCardBounds()
        {
            if (!ShowBottomTimeText)
            {
                return new Rectangle(0, 0, Width, Height);
            }
            int cx = Width / 2;
            int textSpace = 22;
            int availableH = Height - textSpace;
            int R = Math.Max(50, Math.Min(cx - 10, (availableH - 8) / 2));
            int cy = 4 + R;
            int cardSize = R * 2;
            int cardX = (Width - cardSize) / 2;
            int cardY = (cy - cardSize / 2);
            return new Rectangle(cardX, cardY, cardSize, cardSize);
        }

        protected override void OnResize(EventArgs e)
        {
            base.OnResize(e);
            UpdateChildControlLayout();
        }

        protected override void OnControlAdded(ControlEventArgs e)
        {
            base.OnControlAdded(e);
            UpdateChildControlLayout();
        }

        public void UpdateChildControlLayout()
        {
            Rectangle cardBounds = GetThumbnailCardBounds();
            foreach (Control c in Controls)
            {
                if (c is FavoriteButton)
                {
                    c.Location = new Point(cardBounds.Right - c.Width - 6, cardBounds.Top + 6);
                    c.BringToFront();
                }
            }
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = System.Drawing.Text.TextRenderingHint.ClearTypeGridFit;

            int cx = Width / 2;
            int textSpace = ShowBottomTimeText ? 22 : 0;
            int availableH = Height - textSpace;
            int R = Math.Max(50, Math.Min(cx - 10, (availableH - 8) / 2));
            int cy = 4 + R;
            int rLabel = (int)(R * 0.44f); // Center artwork sticker radius

            // Permanently rounded card thumbnail (no vinyl record mode)
            if (!ShowBottomTimeText)
            {
                // Maximized template: rounded card fills the full bounds of ArtworkBox neatly
                DrawRoundedCard(g, 0, 0, Width, Height, CardCornerRadius);
            }
            else
            {
                int cardSize = R * 2;
                int cardX = (Width - cardSize) / 2;
                int cardY = (cy - cardSize / 2);
                float corner = Math.Max(12f, cardSize * 0.10f);
                DrawRoundedCard(g, cardX, cardY, cardSize, cardSize, corner);
            }

            // Text below the artwork (Time display or "Chưa phát hiện Audio")
            if (ShowBottomTimeText)
            {
                DrawBottomTimeText(g, cy + R + 3);
            }

            base.OnPaint(e);
        }

        private void DrawVinylRecord(Graphics g, int cx, int cy, int R, int rLabel)
        {
            // 1. Soft Ambient Drop Shadow under the vinyl disc
            using (SolidBrush shadowBrush = new SolidBrush(Color.FromArgb(50, 0, 0, 0)))
            {
                g.FillEllipse(shadowBrush, cx - R + 2, cy - R + 5, 2 * R, 2 * R);
            }

            // 2. Draw Rotating Vinyl Components (Disc Body, Grooves, Center Artwork)
            GraphicsState state = g.Save();

            if (_rotationAngle != 0f)
            {
                // Rotate disc around its center point
                g.TranslateTransform(cx, cy);
                g.RotateTransform(_rotationAngle);
                g.TranslateTransform(-cx, -cy);
            }

            // Outer vinyl disc body (Deep obsidian black)
            using (SolidBrush discBrush = new SolidBrush(Color.FromArgb(18, 18, 18)))
            {
                g.FillEllipse(discBrush, cx - R, cy - R, 2 * R, 2 * R);
            }

            // Outer bevel rim
            using (Pen rimPen = new Pen(Color.FromArgb(45, 45, 45), 1.5f))
            {
                g.DrawEllipse(rimPen, cx - R, cy - R, 2 * R, 2 * R);
            }

            // High-fidelity sound grooves
            using (Pen groovePen = new Pen(Color.FromArgb(28, 28, 28), 1.0f))
            {
                int[] grooves = new int[] { 60, 55, 50, 45, 40, 35 };
                for (int i = 0; i < grooves.Length; i++)
                {
                    int gr = grooves[i];
                    g.DrawEllipse(groovePen, cx - gr, cy - gr, 2 * gr, 2 * gr);
                }
            }

            // Center Label / Album Artwork
            if (_image != null)
            {
                // Circular clipping for the vinyl center sticker
                using (GraphicsPath clipPath = new GraphicsPath())
                {
                    clipPath.AddEllipse(cx - rLabel, cy - rLabel, 2 * rLabel, 2 * rLabel);
                    Region oldClip = g.Clip;
                    g.SetClip(clipPath, CombineMode.Intersect);
                    g.InterpolationMode = InterpolationMode.HighQualityBilinear;
                    g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                    g.DrawImage(_image, cx - rLabel, cy - rLabel, 2 * rLabel, 2 * rLabel);
                    g.Clip = oldClip;
                }

                // Fine border around center artwork
                using (Pen labelBorder = new Pen(Color.FromArgb(100, 255, 255, 255), 1.5f))
                {
                    g.DrawEllipse(labelBorder, cx - rLabel, cy - rLabel, 2 * rLabel, 2 * rLabel);
                }
            }
            else
            {
                // Empty state: Golden-amber vinyl label matching the cyber theme
                using (SolidBrush labelBrush = new SolidBrush(Color.FromArgb(43, 16, 127)))
                using (Pen labelBorder = new Pen(Color.FromArgb(255, 38, 128), 1.2f))
                {
                    g.FillEllipse(labelBrush, cx - rLabel, cy - rLabel, 2 * rLabel, 2 * rLabel);
                    g.DrawEllipse(labelBorder, cx - rLabel, cy - rLabel, 2 * rLabel, 2 * rLabel);
                }

                // Decorative inner ring on label
                using (Pen innerRing = new Pen(Color.FromArgb(140, 100, 10), 1.0f))
                {
                    g.DrawEllipse(innerRing, cx - 18, cy - 18, 36, 36);
                }
            }

            // Restore from rotation transform so specular highlights stay fixed
            g.Restore(state);

            // 3. Ambient Specular Sheen (Reflections stay fixed while the vinyl spins underneath)
            using (GraphicsPath sheenPath = new GraphicsPath())
            {
                sheenPath.AddPie(cx - R + 2, cy - R + 2, 2 * R - 4, 2 * R - 4, 35, 30);
                sheenPath.AddPie(cx - R + 2, cy - R + 2, 2 * R - 4, 2 * R - 4, 215, 30);
                using (SolidBrush sheenBrush = new SolidBrush(Color.FromArgb(14, 255, 255, 255)))
                {
                    g.FillPath(sheenBrush, sheenPath);
                }
            }

            // 4. Center Spindle Hole (metallic silver ring with dark hole)
            using (SolidBrush holeBrush = new SolidBrush(Color.FromArgb(18, 18, 18)))
            using (Pen silverPen = new Pen(Color.FromArgb(200, 200, 200), 1.2f))
            {
                g.FillEllipse(holeBrush, cx - 4, cy - 4, 8, 8);
                g.DrawEllipse(silverPen, cx - 4, cy - 4, 8, 8);
            }
        }

        private void DrawRoundedCard(Graphics g, int cardX, int cardY, int cardW, int cardH, float radius)
        {
            Rectangle cardRect = new Rectangle(cardX, cardY, cardW, cardH);

            // 1. Soft Ambient Drop Shadow under the card (compact mode)
            if (ShowBottomTimeText)
            {
                Rectangle shadowRect = new Rectangle(cardX + 2, cardY + 5, cardW - 4, cardH - 2);
                using (GraphicsPath shadowPath = CreateRoundedRectanglePath(shadowRect, radius))
                using (SolidBrush shadowBrush = new SolidBrush(Color.FromArgb(60, 0, 0, 0)))
                {
                    g.FillPath(shadowBrush, shadowPath);
                }
            }

            // 2. Main Rounded Card Body
            using (GraphicsPath cardPath = CreateRoundedRectanglePath(cardRect, radius))
            {
                if (_image != null)
                {
                    // Draw Album Artwork clipped inside rounded card
                    GraphicsState state = g.Save();
                    Region oldClip = g.Clip;
                    g.SetClip(cardPath, CombineMode.Intersect);
                    g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                    g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                    g.DrawImage(_image, cardRect);

                    // Subtle top specular reflection gradient (giving it glass / tactile card sheen)
                    Rectangle sheenRect = new Rectangle(cardX, cardY, cardW, cardH / 2);
                    using (LinearGradientBrush sheenBrush = new LinearGradientBrush(
                        sheenRect,
                        Color.FromArgb(36, 255, 255, 255),
                        Color.FromArgb(0, 255, 255, 255),
                        LinearGradientMode.Vertical))
                    {
                        g.FillRectangle(sheenBrush, sheenRect);
                    }

                    if (!ShowBottomTimeText)
                    {
                        // Dark gradient scrim at the bottom to ensure title, seekbar & controls pop over bright album art
                        int scrimH = UseWebAppOverlay ? (int)(cardH * 0.62f) : (int)(cardH * 0.44f);
                        Rectangle scrimRect = new Rectangle(cardX, cardY + cardH - scrimH, cardW, scrimH);
                        using (LinearGradientBrush scrimBrush = new LinearGradientBrush(
                            scrimRect,
                            Color.FromArgb(0, 6, 3, 14),
                            Color.FromArgb(UseWebAppOverlay ? 242 : 170, 6, 3, 14),
                            LinearGradientMode.Vertical))
                        {
                            g.FillRectangle(scrimBrush, scrimRect);
                        }
                    }

                    if (_visualizerEnabled && _hasSpectrumEnergy)
                    {
                        DrawSpectrumBars(g, cardX, cardY, cardW, cardH);
                    }

                    g.Clip = oldClip;
                    g.Restore(state);
                }
                else
                {
                    // Empty state (no song): 70% opacity background gradient matching user requirement
                    using (LinearGradientBrush bgBrush = new LinearGradientBrush(
                        cardRect,
                        Color.FromArgb(178, 0x22, 0x1A, 0x36),
                        Color.FromArgb(178, 0x14, 0x0F, 0x22),
                        LinearGradientMode.Vertical))
                    {
                        g.FillPath(bgBrush, cardPath);
                    }

                    // Draw stylized vector music note
                    int centerNoteX = cardX + cardW / 2;
                    int centerNoteY = cardY + cardH / 2 - 4;
                    DrawStylizedMusicNote(g, centerNoteX, centerNoteY);
                }

                // 1px Glass border around the card (matching Android: White 22% to White 5%)
                int borderAlpha1 = (_image == null) ? 40 : 56;
                int borderAlpha2 = (_image == null) ? 12 : 16;
                using (LinearGradientBrush borderBrush = new LinearGradientBrush(
                    cardRect,
                    Color.FromArgb(borderAlpha1, 255, 255, 255),
                    Color.FromArgb(borderAlpha2, 255, 255, 255),
                    LinearGradientMode.Vertical))
                using (Pen borderPen = new Pen(borderBrush, 1.2f))
                {
                    g.DrawPath(borderPen, cardPath);
                }
            }
        }

        private void DrawSpectrumBars(Graphics g, int cardX, int cardY, int cardW, int cardH)
        {
            int count = _spectrum.Length;
            int padX = 12;
            int availW = Math.Max(40, cardW - padX * 2);
            float step = (float)availW / count;
            float barW = Math.Max(2f, step * 0.58f);
            float baseY = UseWebAppOverlay ? (cardY + cardH * 0.69f) : (cardY + cardH - 6f);
            float maxH = Math.Max(24f, cardH * (UseWebAppOverlay ? 0.24f : 0.30f));

            using (LinearGradientBrush barBrush = new LinearGradientBrush(
                new PointF(0, baseY - maxH),
                new PointF(0, baseY + 1f),
                Color.FromArgb(205, _visSecondary),
                Color.FromArgb(145, _visAccent)))
            using (SolidBrush peakBrush = new SolidBrush(Color.FromArgb(220, 255, 255, 255)))
            {
                for (int i = 0; i < count; i++)
                {
                    float val = _spectrum[i];
                    float pk = _spectrumPeaks[i];
                    if (val <= 0.004f && pk <= 0.004f) continue;

                    float x = cardX + padX + i * step + (step - barW) * 0.5f;
                    float h = Math.Max(2f, val * maxH);
                    float y = baseY - h;

                    Rectangle barRect = new Rectangle((int)Math.Round(x), (int)Math.Round(y), Math.Max(2, (int)Math.Round(barW)), Math.Max(2, (int)Math.Round(h)));
                    using (GraphicsPath bp = CreateRoundedRectanglePath(barRect, Math.Min(barW * 0.5f, 2.5f)))
                    {
                        g.FillPath(barBrush, bp);
                    }

                    if (pk > val + 0.03f)
                    {
                        float py = baseY - pk * maxH - 2f;
                        g.FillRectangle(peakBrush, x, py, barW, 1.5f);
                    }
                }
            }
        }

        private void DrawStylizedMusicNote(Graphics g, int cx, int cy)
        {
            // Stylized vector double music note in neon pink (#FF2680)
            using (SolidBrush noteBrush = new SolidBrush(Color.FromArgb(210, 255, 38, 128)))
            using (Pen stemPen = new Pen(Color.FromArgb(210, 255, 38, 128), 3.0f))
            {
                stemPen.StartCap = LineCap.Round;
                stemPen.EndCap = LineCap.Round;

                // Note head 1 (tilted ellipse)
                GraphicsState s1 = g.Save();
                g.TranslateTransform(cx - 16, cy + 12);
                g.RotateTransform(-25f);
                g.FillEllipse(noteBrush, -9, -6, 18, 13);
                g.Restore(s1);

                // Note head 2 (tilted ellipse)
                GraphicsState s2 = g.Save();
                g.TranslateTransform(cx + 10, cy + 6);
                g.RotateTransform(-25f);
                g.FillEllipse(noteBrush, -9, -6, 18, 13);
                g.Restore(s2);

                // Vertical stems
                g.DrawLine(stemPen, cx - 9, cy + 10, cx - 9, cy - 15);
                g.DrawLine(stemPen, cx + 17, cy + 4, cx + 17, cy - 21);

                // Top connecting beam
                using (GraphicsPath beamPath = new GraphicsPath())
                {
                    beamPath.AddPolygon(new PointF[]
                    {
                        new PointF(cx - 10, cy - 11),
                        new PointF(cx + 18, cy - 17),
                        new PointF(cx + 18, cy - 23),
                        new PointF(cx - 10, cy - 17)
                    });
                    g.FillPath(noteBrush, beamPath);
                }
            }

            // "Kahoii Music" subtitle under the note (like Android app)
            using (Font noteFont = new Font("Segoe UI", 7.5f, FontStyle.Bold))
            using (SolidBrush textBrush = new SolidBrush(Color.FromArgb(140, 255, 255, 255)))
            using (StringFormat sf = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
            {
                Rectangle textRect = new Rectangle(cx - 50, cy + 28, 100, 16);
                g.DrawString("Kahoii Music", noteFont, textBrush, textRect, sf);
            }
        }

        private void DrawBottomTimeText(Graphics g, int textY)
        {
            if (string.IsNullOrEmpty(_timeText))
            {
                return;
            }

            string displayTime = _timeText;
            using (Font textFont = new Font("Segoe UI", 9.0f, FontStyle.Regular))
            using (SolidBrush textShadow = new SolidBrush(Color.FromArgb(140, 0, 0, 0)))
            using (SolidBrush textBrush = new SolidBrush(Color.FromArgb(240, 240, 240)))
            using (StringFormat sf = new StringFormat())
            {
                sf.Alignment = StringAlignment.Center;
                sf.LineAlignment = StringAlignment.Center;
                Rectangle textRectShadow = new Rectangle(0, textY + 1, Width, 18);
                Rectangle textRect = new Rectangle(0, textY, Width, 18);
                g.DrawString(displayTime, textFont, textShadow, textRectShadow, sf);
                g.DrawString(displayTime, textFont, textBrush, textRect, sf);
            }
        }

        private static GraphicsPath CreateRoundedRectanglePath(Rectangle rect, float radius)
        {
            GraphicsPath path = new GraphicsPath();
            float diameter = radius * 2f;
            RectangleF arc = new RectangleF(rect.X, rect.Y, diameter, diameter);

            // Top-left
            path.AddArc(arc, 180, 90);
            // Top-right
            arc.X = rect.Right - diameter;
            path.AddArc(arc, 270, 90);
            // Bottom-right
            arc.Y = rect.Bottom - diameter;
            path.AddArc(arc, 0, 90);
            // Bottom-left
            arc.X = rect.Left;
            path.AddArc(arc, 90, 90);

            path.CloseFigure();
            return path;
        }
    }
}
