using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using KahoiiMusic.Models;
using KahoiiMusic.Services;

namespace KahoiiMusic
{
    public class MiniPlayerForm : Form
    {
        [DllImport("dwmapi.dll")]
        private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

        private readonly AudioPlayerService _player;
        private readonly float[] _spectrum = new float[24];
        private Image _art;
        private string _title = "Chưa phát hiện Audio";
        private string _artist = "";
        private Color _accent = Color.FromArgb(255, 45, 120);
        private Color _secondary = Color.FromArgb(168, 85, 247);
        private Color _bgTop = Color.FromArgb(24, 18, 38);
        private Color _bgBottom = Color.FromArgb(14, 11, 22);

        private bool _dragging = false;
        private Point _dragStart;
        private int _hoverBtn = -1; // 0=Prev, 1=Play, 2=Next, 3=Fav, 4=Pin, 5=Expand, 6=Close
        private bool _isPinned = true;
        private bool _isSeekHover = false;

        public event EventHandler RestoreMainRequested;

        public MiniPlayerForm(AudioPlayerService player)
        {
            _player = player;
            FormBorderStyle = FormBorderStyle.None;
            Size = new Size(376, 108);
            StartPosition = FormStartPosition.Manual;
            TopMost = true;
            ShowInTaskbar = false;
            DoubleBuffered = true;
            BackColor = _bgBottom;

            Rectangle wa = Screen.PrimaryScreen.WorkingArea;
            Location = new Point(wa.Right - Width - 20, wa.Bottom - Height - 20);
        }

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            try
            {
                int pref = 2;
                DwmSetWindowAttribute(Handle, 33, ref pref, sizeof(int));
            }
            catch { }
        }

        public void SetTheme(DynamicThemePalette theme)
        {
            if (theme == null) return;
            _accent = theme.AccentColor;
            _secondary = theme.SecondaryAccentColor;
            _bgTop = ColorExtractorService.Lerp(Color.FromArgb(26, 20, 38), theme.CompactTop, 0.35f);
            _bgBottom = ColorExtractorService.Lerp(Color.FromArgb(14, 11, 22), theme.CompactBottom, 0.35f);
            Invalidate();
        }

        public void UpdateTrackInfo(string title, string artist, Image artwork)
        {
            _title = string.IsNullOrWhiteSpace(title) ? "Chưa phát hiện Audio" : title;
            _artist = artist ?? string.Empty;
            if (artwork != null) _art = artwork;
            Invalidate();
        }

        public void UpdateSpectrum(float[] full32)
        {
            if (full32 == null || !Visible) return;
            for (int i = 0; i < _spectrum.Length; i++)
            {
                int srcIdx = Math.Min(full32.Length - 1, (i * full32.Length) / _spectrum.Length);
                float t = Math.Max(0f, Math.Min(1f, full32[srcIdx]));
                _spectrum[i] = t > _spectrum[i]
                    ? _spectrum[i] * 0.4f + t * 0.6f
                    : _spectrum[i] * 0.78f + t * 0.22f;
            }
            Invalidate();
        }

        private Rectangle ArtRect => new Rectangle(12, 14, 80, 80);
        private Rectangle PrevRect => new Rectangle(104, 58, 28, 28);
        private Rectangle PlayRect => new Rectangle(138, 55, 34, 34);
        private Rectangle NextRect => new Rectangle(178, 58, 28, 28);
        private Rectangle FavRect => new Rectangle(216, 58, 28, 28);
        private Rectangle PinRect => new Rectangle(284, 8, 24, 24);
        private Rectangle ExpandRect => new Rectangle(312, 8, 24, 24);
        private Rectangle CloseRect => new Rectangle(340, 8, 24, 24);
        private Rectangle ProgressRect => new Rectangle(104, 95, 256, 5);

        private int HitTestButton(Point pt)
        {
            if (PrevRect.Contains(pt)) return 0;
            if (PlayRect.Contains(pt)) return 1;
            if (NextRect.Contains(pt)) return 2;
            if (FavRect.Contains(pt)) return 3;
            if (PinRect.Contains(pt)) return 4;
            if (ExpandRect.Contains(pt)) return 5;
            if (CloseRect.Contains(pt)) return 6;
            return -1;
        }

        protected override void OnMouseDown(MouseEventArgs e)
        {
            base.OnMouseDown(e);
            if (e.Button != MouseButtons.Left) return;

            Rectangle seekHit = new Rectangle(ProgressRect.X, ProgressRect.Y - 6, ProgressRect.Width, 16);
            if (seekHit.Contains(e.Location) && _player != null && _player.HasTrack)
            {
                float ratio = (float)(e.X - ProgressRect.X) / Math.Max(1, ProgressRect.Width);
                _player.SeekNormalized(Math.Max(0f, Math.Min(1f, ratio)));
                return;
            }

            int btn = HitTestButton(e.Location);
            if (btn >= 0)
            {
                switch (btn)
                {
                    case 0: _player?.PlayPrevious(); break;
                    case 1: _player?.TogglePlayPause(); break;
                    case 2: _player?.PlayNext(); break;
                    case 3:
                        if (_player != null && !string.IsNullOrEmpty(_player.CurrentVideoId))
                        {
                            FavoritesService.ToggleFavorite(new PlaylistItem
                            {
                                Id = _player.CurrentVideoId,
                                Title = _title,
                                Author = _artist,
                                DurationSeconds = (int)_player.TotalDuration.TotalSeconds
                            });
                            Invalidate();
                        }
                        break;
                    case 4:
                        _isPinned = !_isPinned;
                        TopMost = _isPinned;
                        Invalidate();
                        break;
                    case 5:
                        RestoreMainRequested?.Invoke(this, EventArgs.Empty);
                        break;
                    case 6:
                        Hide();
                        break;
                }
                return;
            }

            _dragging = true;
            _dragStart = e.Location;
        }

        protected override void OnMouseDoubleClick(MouseEventArgs e)
        {
            base.OnMouseDoubleClick(e);
            if (ArtRect.Contains(e.Location))
            {
                RestoreMainRequested?.Invoke(this, EventArgs.Empty);
            }
        }

        protected override void OnMouseMove(MouseEventArgs e)
        {
            base.OnMouseMove(e);
            if (_dragging)
            {
                Location = new Point(Location.X + e.X - _dragStart.X, Location.Y + e.Y - _dragStart.Y);
                return;
            }
            int b = HitTestButton(e.Location);
            Rectangle seekHit = new Rectangle(ProgressRect.X, ProgressRect.Y - 6, ProgressRect.Width, 16);
            bool sh = seekHit.Contains(e.Location);
            if (b != _hoverBtn || sh != _isSeekHover)
            {
                _hoverBtn = b;
                _isSeekHover = sh;
                Cursor = (b >= 0 || sh) ? Cursors.Hand : Cursors.Default;
                Invalidate();
            }
        }

        protected override void OnMouseUp(MouseEventArgs e)
        {
            base.OnMouseUp(e);
            _dragging = false;
        }

        protected override void OnMouseLeave(EventArgs e)
        {
            base.OnMouseLeave(e);
            _hoverBtn = -1;
            _isSeekHover = false;
            Invalidate();
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            base.OnPaint(e);
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = System.Drawing.Text.TextRenderingHint.ClearTypeGridFit;

            Rectangle full = new Rectangle(0, 0, Width, Height);
            using (LinearGradientBrush bg = new LinearGradientBrush(full, _bgTop, _bgBottom, 35f))
            {
                g.FillRectangle(bg, full);
            }

            // Live mini spectrum bars on bottom-right background
            float step = 256f / _spectrum.Length;
            for (int i = 0; i < _spectrum.Length; i++)
            {
                float v = _spectrum[i];
                if (v <= 0.01f) continue;
                float bh = Math.Max(2f, v * 34f);
                float bx = 104 + i * step;
                using (SolidBrush sb = new SolidBrush(Color.FromArgb(48, _accent)))
                {
                    g.FillRectangle(sb, bx, 93 - bh, Math.Max(2f, step - 3f), bh);
                }
            }

            // Artwork
            using (GraphicsPath artPath = RoundedPath(ArtRect, 12))
            {
                if (_art != null)
                {
                    Region old = g.Clip;
                    g.SetClip(artPath);
                    g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                    g.DrawImage(_art, ArtRect);
                    g.Clip = old;
                }
                else
                {
                    using (SolidBrush eb = new SolidBrush(Color.FromArgb(40, 32, 58)))
                        g.FillPath(eb, artPath);
                }
                using (Pen ap = new Pen(Color.FromArgb(75, 255, 255, 255), 1f))
                    g.DrawPath(ap, artPath);
            }

            // Title & Artist
            using (Font tf = new Font("Segoe UI", 10f, FontStyle.Bold))
            using (Font af = new Font("Segoe UI", 8.5f))
            using (SolidBrush tb = new SolidBrush(Color.White))
            using (SolidBrush ab = new SolidBrush(Color.FromArgb(190, 190, 215)))
            using (StringFormat sf = new StringFormat { Trimming = StringTrimming.EllipsisCharacter, FormatFlags = StringFormatFlags.NoWrap })
            {
                g.DrawString(_title, tf, tb, new RectangleF(104, 14, 174, 20), sf);
                g.DrawString(_artist, af, ab, new RectangleF(104, 34, 174, 18), sf);
            }

            // Top right icon buttons (Pin, Expand, Close)
            DrawIconChip(g, PinRect, "📌", _hoverBtn == 4, _isPinned ? _accent : Color.FromArgb(180, 180, 200));
            DrawIconChip(g, ExpandRect, "⤢", _hoverBtn == 5, Color.White);
            DrawIconChip(g, CloseRect, "✕", _hoverBtn == 6, Color.FromArgb(220, 220, 235));

            // Playback controls
            DrawMediaGlyph(g, PrevRect, 0, _hoverBtn == 0);
            DrawPlayCircle(g, PlayRect, _player != null && _player.IsPlaying, _hoverBtn == 1);
            DrawMediaGlyph(g, NextRect, 2, _hoverBtn == 2);

            bool isFav = _player != null && !string.IsNullOrEmpty(_player.CurrentVideoId) && FavoritesService.IsFavorite(_player.CurrentVideoId);
            DrawIconChip(g, FavRect, isFav ? "♥" : "♡", _hoverBtn == 3, isFav ? _accent : Color.FromArgb(200, 200, 220));

            // Progress bar
            float prog = (_player != null) ? Math.Max(0f, Math.Min(1f, _player.Progress)) : 0f;
            using (GraphicsPath bgP = RoundedPath(ProgressRect, 2))
            using (SolidBrush bgB = new SolidBrush(Color.FromArgb(55, 255, 255, 255)))
                g.FillPath(bgB, bgP);

            int fillW = (int)(ProgressRect.Width * prog);
            if (fillW > 2)
            {
                Rectangle fillR = new Rectangle(ProgressRect.X, ProgressRect.Y, fillW, ProgressRect.Height);
                using (GraphicsPath fp = RoundedPath(fillR, 2))
                using (LinearGradientBrush fb = new LinearGradientBrush(fillR, _accent, _secondary, LinearGradientMode.Horizontal))
                    g.FillPath(fb, fp);
            }

            using (Pen border = new Pen(Color.FromArgb(110, _secondary), 1.2f))
                g.DrawRectangle(border, 0, 0, Width - 1, Height - 1);
        }

        private void DrawIconChip(Graphics g, Rectangle r, string glyph, bool hover, Color fg)
        {
            if (hover)
            {
                using (GraphicsPath gp = RoundedPath(r, 6))
                using (SolidBrush hb = new SolidBrush(Color.FromArgb(45, 255, 255, 255)))
                    g.FillPath(hb, gp);
            }
            using (Font f = new Font("Segoe UI Symbol", 9.5f, FontStyle.Bold))
            using (SolidBrush b = new SolidBrush(fg))
            using (StringFormat sf = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
                g.DrawString(glyph, f, b, r, sf);
        }

        private void DrawMediaGlyph(Graphics g, Rectangle r, int kind, bool hover)
        {
            Color c = hover ? Color.White : Color.FromArgb(215, 215, 235);
            using (SolidBrush b = new SolidBrush(c))
            {
                int cx = r.X + r.Width / 2;
                int cy = r.Y + r.Height / 2;
                if (kind == 0) // Prev
                {
                    g.FillRectangle(b, cx - 6, cy - 5, 2.2f, 10f);
                    g.FillPolygon(b, new PointF[] { new PointF(cx + 5, cy - 5), new PointF(cx - 3, cy), new PointF(cx + 5, cy + 5) });
                }
                else // Next
                {
                    g.FillRectangle(b, cx + 4, cy - 5, 2.2f, 10f);
                    g.FillPolygon(b, new PointF[] { new PointF(cx - 5, cy - 5), new PointF(cx + 3, cy), new PointF(cx - 5, cy + 5) });
                }
            }
        }

        private void DrawPlayCircle(Graphics g, Rectangle r, bool isPlaying, bool hover)
        {
            Color c1 = hover ? ColorExtractorService.Lerp(_accent, Color.White, 0.2f) : _accent;
            using (LinearGradientBrush gb = new LinearGradientBrush(r, c1, _secondary, 45f))
                g.FillEllipse(gb, r);
            using (SolidBrush wb = new SolidBrush(Color.White))
            {
                int cx = r.X + r.Width / 2;
                int cy = r.Y + r.Height / 2;
                if (isPlaying)
                {
                    g.FillRectangle(wb, cx - 4, cy - 5, 3, 10);
                    g.FillRectangle(wb, cx + 2, cy - 5, 3, 10);
                }
                else
                {
                    g.FillPolygon(wb, new PointF[] { new PointF(cx - 3, cy - 5), new PointF(cx + 6, cy), new PointF(cx - 3, cy + 5) });
                }
            }
        }

        private static GraphicsPath RoundedPath(Rectangle r, int radius)
        {
            GraphicsPath p = new GraphicsPath();
            int d = Math.Min(radius * 2, Math.Min(r.Width, r.Height));
            if (d <= 0) { p.AddRectangle(r); return p; }
            p.AddArc(r.X, r.Y, d, d, 180, 90);
            p.AddArc(r.Right - d, r.Y, d, d, 270, 90);
            p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
            p.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
            p.CloseFigure();
            return p;
        }
    }
}
