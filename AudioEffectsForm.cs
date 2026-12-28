using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using KahoiiMusic.Services;

namespace KahoiiMusic
{
    public class AudioEffectsForm : Form
    {
        [DllImport("dwmapi.dll")]
        private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

        private AudioEffectsConfig _cfg;
        private List<EqPresetInfo> _presets;
        private Color _accent = Color.FromArgb(255, 45, 120);
        private Color _secondary = Color.FromArgb(168, 85, 247);

        private bool _draggingWindow = false;
        private Point _dragStart;

        private CheckBox _chkEq;
        private CheckBox _chkNorm;
        private CheckBox _chkVis;
        private TrackBar _tbCrossfade;
        private Label _lblCrossfadeVal;
        private FlowLayoutPanel _presetFlow;
        private EqCanvasPanel _eqCanvas;
        private Button _btnReset;
        private Button _btnClose;

        public AudioEffectsForm()
        {
            FormBorderStyle = FormBorderStyle.None;
            StartPosition = FormStartPosition.CenterParent;
            Size = new Size(640, 445);
            BackColor = Color.FromArgb(18, 15, 28);
            ForeColor = Color.White;
            DoubleBuffered = true;
            ShowInTaskbar = false;
            KeyPreview = true;

            _cfg = AudioEffectsService.GetConfig();
            _presets = AudioEffectsService.GetPresets();

            BuildUi();
            ApplyConfigToUi();
            KeyDown += (s, e) => { if (e.KeyCode == Keys.Escape) Close(); };
        }

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            try
            {
                int pref = 2; // DWMWCP_ROUND
                DwmSetWindowAttribute(Handle, 33, ref pref, sizeof(int));
            }
            catch { }
        }

        public void SetTheme(DynamicThemePalette theme)
        {
            if (theme == null) return;
            _accent = theme.AccentColor;
            _secondary = theme.SecondaryAccentColor;
            BackColor = ColorExtractorService.Lerp(Color.FromArgb(18, 15, 28), theme.CompactBottom, 0.25f);
            _eqCanvas?.SetColors(_accent, _secondary);
            RefreshPresetButtons();
            Invalidate();
        }

        private void BuildUi()
        {
            // Header bar
            Panel header = new Panel
            {
                Dock = DockStyle.Top,
                Height = 46,
                BackColor = Color.Transparent,
                Padding = new Padding(16, 8, 12, 6)
            };
            header.MouseDown += Header_MouseDown;
            header.MouseMove += Header_MouseMove;
            header.MouseUp += (s, e) => _draggingWindow = false;

            Label lblTitle = new Label
            {
                Text = "Bộ Xử Lý Âm Thanh & Equalizer (Rust DSP)",
                Font = new Font("Segoe UI", 11.5f, FontStyle.Bold),
                ForeColor = Color.White,
                AutoSize = true,
                Location = new Point(16, 12)
            };
            lblTitle.MouseDown += Header_MouseDown;
            lblTitle.MouseMove += Header_MouseMove;
            lblTitle.MouseUp += (s, e) => _draggingWindow = false;

            _btnClose = new Button
            {
                Text = "✕",
                Size = new Size(30, 30),
                Location = new Point(Width - 40, 8),
                FlatStyle = FlatStyle.Flat,
                ForeColor = Color.FromArgb(200, 200, 215),
                BackColor = Color.FromArgb(36, 30, 52),
                Cursor = Cursors.Hand,
                Font = new Font("Segoe UI", 9.5f, FontStyle.Bold)
            };
            _btnClose.FlatAppearance.BorderSize = 0;
            _btnClose.Click += (s, e) => Close();

            _chkEq = new CheckBox
            {
                Text = "Bật Equalizer",
                AutoSize = true,
                Location = new Point(Width - 165, 13),
                ForeColor = Color.White,
                Font = new Font("Segoe UI", 9.5f, FontStyle.Bold),
                Cursor = Cursors.Hand
            };
            _chkEq.CheckedChanged += (s, e) =>
            {
                _cfg.EqEnabled = _chkEq.Checked;
                AudioEffectsService.SetConfig(_cfg, true);
                _eqCanvas.Invalidate();
            };

            header.Controls.Add(lblTitle);
            header.Controls.Add(_chkEq);
            header.Controls.Add(_btnClose);
            Controls.Add(header);

            // Preset chips
            _presetFlow = new FlowLayoutPanel
            {
                Location = new Point(16, 52),
                Size = new Size(Width - 32, 36),
                BackColor = Color.Transparent,
                WrapContents = true
            };
            foreach (var p in _presets)
            {
                Button btn = new Button
                {
                    Text = p.Name,
                    Tag = p,
                    AutoSize = true,
                    Height = 28,
                    Margin = new Padding(0, 2, 6, 2),
                    Padding = new Padding(8, 0, 8, 0),
                    FlatStyle = FlatStyle.Flat,
                    Font = new Font("Segoe UI", 8.5f, FontStyle.Bold),
                    Cursor = Cursors.Hand
                };
                btn.FlatAppearance.BorderSize = 1;
                btn.Click += (s, e) =>
                {
                    if (btn.Tag is EqPresetInfo pr)
                    {
                        _cfg.EqEnabled = true;
                        _cfg.PresetName = pr.Name;
                        _cfg.PreampDb = pr.PreampDb;
                        if (pr.BandsDb != null && pr.BandsDb.Length == 10)
                            Array.Copy(pr.BandsDb, _cfg.BandsDb, 10);
                        _chkEq.Checked = true;
                        _eqCanvas.SetBands(_cfg.PreampDb, _cfg.BandsDb);
                        RefreshPresetButtons();
                        AudioEffectsService.SetConfig(_cfg, true);
                    }
                };
                _presetFlow.Controls.Add(btn);
            }
            Controls.Add(_presetFlow);

            // Interactive 10-band + Preamp EQ Canvas
            _eqCanvas = new EqCanvasPanel
            {
                Location = new Point(16, 94),
                Size = new Size(Width - 32, 232)
            };
            _eqCanvas.BandChanging += (s, ev) =>
            {
                _cfg.EqEnabled = true;
                _cfg.PresetName = "Custom";
                _cfg.PreampDb = _eqCanvas.PreampDb;
                Array.Copy(_eqCanvas.BandsDb, _cfg.BandsDb, 10);
                if (!_chkEq.Checked) _chkEq.Checked = true;
                AudioEffectsService.SetConfig(_cfg, save: false);
            };
            _eqCanvas.BandCommitted += (s, ev) =>
            {
                _cfg.PresetName = "Custom";
                _cfg.PreampDb = _eqCanvas.PreampDb;
                Array.Copy(_eqCanvas.BandsDb, _cfg.BandsDb, 10);
                RefreshPresetButtons();
                AudioEffectsService.SetConfig(_cfg, save: true);
            };
            Controls.Add(_eqCanvas);

            // Bottom DSP controls card
            Panel bottom = new Panel
            {
                Location = new Point(16, 336),
                Size = new Size(Width - 32, 92),
                BackColor = Color.FromArgb(26, 22, 40)
            };

            _chkNorm = new CheckBox
            {
                Text = "Chuẩn hóa âm lượng (Auto-Normalize)",
                AutoSize = true,
                Location = new Point(14, 12),
                ForeColor = Color.FromArgb(230, 230, 245),
                Font = new Font("Segoe UI", 9f, FontStyle.Bold),
                Cursor = Cursors.Hand
            };
            _chkNorm.CheckedChanged += (s, e) =>
            {
                _cfg.NormalizeEnabled = _chkNorm.Checked;
                AudioEffectsService.SetConfig(_cfg, true);
            };

            _chkVis = new CheckBox
            {
                Text = "Sóng nhạc Visualizer 60fps",
                AutoSize = true,
                Location = new Point(315, 12),
                ForeColor = Color.FromArgb(230, 230, 245),
                Font = new Font("Segoe UI", 9f, FontStyle.Bold),
                Cursor = Cursors.Hand
            };
            _chkVis.CheckedChanged += (s, e) =>
            {
                _cfg.VisualizerEnabled = _chkVis.Checked;
                AudioEffectsService.SetConfig(_cfg, true);
            };

            Label lblCf = new Label
            {
                Text = "Crossfade chuyển bài:",
                AutoSize = true,
                Location = new Point(14, 52),
                ForeColor = Color.FromArgb(200, 200, 220),
                Font = new Font("Segoe UI", 9f)
            };

            _tbCrossfade = new TrackBar
            {
                Location = new Point(155, 45),
                Size = new Size(215, 32),
                Minimum = 0,
                Maximum = 16, // 0.5s steps -> 0..8.0s
                TickStyle = TickStyle.None,
                BackColor = Color.FromArgb(26, 22, 40)
            };
            _tbCrossfade.Scroll += (s, e) =>
            {
                _cfg.CrossfadeMs = _tbCrossfade.Value * 500;
                UpdateCrossfadeLabel();
                AudioEffectsService.SetConfig(_cfg, true);
            };

            _lblCrossfadeVal = new Label
            {
                AutoSize = true,
                Location = new Point(376, 52),
                ForeColor = Color.White,
                Font = new Font("Segoe UI", 9f, FontStyle.Bold)
            };

            _btnReset = new Button
            {
                Text = "Reset Flat",
                Size = new Size(98, 30),
                Location = new Point(bottom.Width - 112, 46),
                FlatStyle = FlatStyle.Flat,
                BackColor = Color.FromArgb(44, 38, 66),
                ForeColor = Color.White,
                Font = new Font("Segoe UI", 8.5f, FontStyle.Bold),
                Cursor = Cursors.Hand
            };
            _btnReset.FlatAppearance.BorderSize = 0;
            _btnReset.Click += (s, e) =>
            {
                _cfg.PresetName = "Flat";
                _cfg.PreampDb = 0f;
                Array.Clear(_cfg.BandsDb, 0, 10);
                _eqCanvas.SetBands(0f, _cfg.BandsDb);
                RefreshPresetButtons();
                AudioEffectsService.SetConfig(_cfg, true);
            };

            bottom.Controls.Add(_chkNorm);
            bottom.Controls.Add(_chkVis);
            bottom.Controls.Add(lblCf);
            bottom.Controls.Add(_tbCrossfade);
            bottom.Controls.Add(_lblCrossfadeVal);
            bottom.Controls.Add(_btnReset);
            Controls.Add(bottom);
        }

        private void ApplyConfigToUi()
        {
            _chkEq.Checked = _cfg.EqEnabled;
            _chkNorm.Checked = _cfg.NormalizeEnabled;
            _chkVis.Checked = _cfg.VisualizerEnabled;
            _tbCrossfade.Value = Math.Max(0, Math.Min(16, _cfg.CrossfadeMs / 500));
            UpdateCrossfadeLabel();
            _eqCanvas.SetBands(_cfg.PreampDb, _cfg.BandsDb);
            RefreshPresetButtons();
        }

        private void UpdateCrossfadeLabel()
        {
            _lblCrossfadeVal.Text = _cfg.CrossfadeMs <= 0
                ? "Tắt"
                : string.Format("{0:0.0}s", _cfg.CrossfadeMs / 1000.0);
        }

        private void RefreshPresetButtons()
        {
            if (_presetFlow == null) return;
            foreach (Control c in _presetFlow.Controls)
            {
                if (c is Button btn && btn.Tag is EqPresetInfo pr)
                {
                    bool active = string.Equals(pr.Name, _cfg.PresetName, StringComparison.OrdinalIgnoreCase);
                    btn.BackColor = active ? _accent : Color.FromArgb(32, 27, 48);
                    btn.ForeColor = active ? Color.White : Color.FromArgb(205, 205, 225);
                    btn.FlatAppearance.BorderColor = active ? _secondary : Color.FromArgb(65, 55, 90);
                }
            }
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            base.OnPaint(e);
            using (Pen border = new Pen(Color.FromArgb(130, _secondary), 1.4f))
            {
                e.Graphics.DrawRectangle(border, 0, 0, Width - 1, Height - 1);
            }
        }

        private void Header_MouseDown(object sender, MouseEventArgs e)
        {
            if (e.Button == MouseButtons.Left)
            {
                _draggingWindow = true;
                _dragStart = e.Location;
            }
        }

        private void Header_MouseMove(object sender, MouseEventArgs e)
        {
            if (_draggingWindow)
            {
                Location = new Point(Location.X + e.X - _dragStart.X, Location.Y + e.Y - _dragStart.Y);
            }
        }

        private class EqCanvasPanel : Panel
        {
            public float PreampDb { get; private set; } = 0f;
            public float[] BandsDb { get; } = new float[10];

            public event EventHandler BandChanging;
            public event EventHandler BandCommitted;

            private Color _accent = Color.FromArgb(255, 45, 120);
            private Color _secondary = Color.FromArgb(168, 85, 247);
            private int _dragIndex = -1; // 0 = Preamp, 1..10 = EQ bands
            private int _hoverIndex = -1;

            public EqCanvasPanel()
            {
                DoubleBuffered = true;
                BackColor = Color.FromArgb(24, 20, 36);
            }

            public void SetColors(Color accent, Color secondary)
            {
                _accent = accent;
                _secondary = secondary;
                Invalidate();
            }

            public void SetBands(float preamp, float[] bands)
            {
                PreampDb = Math.Max(-12f, Math.Min(12f, preamp));
                if (bands != null && bands.Length == 10)
                {
                    Array.Copy(bands, BandsDb, 10);
                }
                Invalidate();
            }

            private Rectangle GetPlotRect() => new Rectangle(34, 24, Width - 48, Height - 56);

            private int GetColumnX(int idx, Rectangle plot)
            {
                // idx 0 is Preamp, 1..10 are 10 bands
                float step = (float)plot.Width / 11f;
                return (int)(plot.Left + step * (idx + 0.5f));
            }

            private float DbToY(float db, Rectangle plot)
            {
                float norm = (12f - Math.Max(-12f, Math.Min(12f, db))) / 24f;
                return plot.Top + norm * plot.Height;
            }

            private float YToDb(int y, Rectangle plot)
            {
                float norm = (float)(y - plot.Top) / Math.Max(1, plot.Height);
                float db = 12f - Math.Max(0f, Math.Min(1f, norm)) * 24f;
                return (float)Math.Round(db * 2f) / 2f; // 0.5 dB step
            }

            private int HitTestColumn(Point pt)
            {
                Rectangle plot = GetPlotRect();
                float step = (float)plot.Width / 11f;
                for (int i = 0; i < 11; i++)
                {
                    int cx = GetColumnX(i, plot);
                    if (Math.Abs(pt.X - cx) <= step * 0.45f && pt.Y >= plot.Top - 14 && pt.Y <= plot.Bottom + 14)
                        return i;
                }
                return -1;
            }

            protected override void OnMouseDown(MouseEventArgs e)
            {
                base.OnMouseDown(e);
                if (e.Button == MouseButtons.Left)
                {
                    int idx = HitTestColumn(e.Location);
                    if (idx >= 0)
                    {
                        _dragIndex = idx;
                        UpdateIndexFromY(idx, e.Y);
                        BandChanging?.Invoke(this, EventArgs.Empty);
                    }
                }
            }

            protected override void OnMouseDoubleClick(MouseEventArgs e)
            {
                base.OnMouseDoubleClick(e);
                int idx = HitTestColumn(e.Location);
                if (idx == 0) PreampDb = 0f;
                else if (idx >= 1 && idx <= 10) BandsDb[idx - 1] = 0f;
                if (idx >= 0)
                {
                    Invalidate();
                    BandCommitted?.Invoke(this, EventArgs.Empty);
                }
            }

            protected override void OnMouseMove(MouseEventArgs e)
            {
                base.OnMouseMove(e);
                if (_dragIndex >= 0)
                {
                    UpdateIndexFromY(_dragIndex, e.Y);
                    BandChanging?.Invoke(this, EventArgs.Empty);
                }
                else
                {
                    int h = HitTestColumn(e.Location);
                    if (h != _hoverIndex)
                    {
                        _hoverIndex = h;
                        Cursor = h >= 0 ? Cursors.SizeNS : Cursors.Default;
                        Invalidate();
                    }
                }
            }

            protected override void OnMouseUp(MouseEventArgs e)
            {
                base.OnMouseUp(e);
                if (_dragIndex >= 0)
                {
                    _dragIndex = -1;
                    BandCommitted?.Invoke(this, EventArgs.Empty);
                }
            }

            private void UpdateIndexFromY(int idx, int y)
            {
                float db = YToDb(y, GetPlotRect());
                if (idx == 0) PreampDb = db;
                else if (idx >= 1 && idx <= 10) BandsDb[idx - 1] = db;
                Invalidate();
            }

            protected override void OnPaint(PaintEventArgs e)
            {
                base.OnPaint(e);
                Graphics g = e.Graphics;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                Rectangle plot = GetPlotRect();

                // Grid lines +12, +6, 0, -6, -12
                using (Font f = new Font("Segoe UI", 7.5f))
                using (SolidBrush txtB = new SolidBrush(Color.FromArgb(145, 145, 170)))
                using (Pen gridP = new Pen(Color.FromArgb(35, 255, 255, 255), 1f))
                using (Pen zeroP = new Pen(Color.FromArgb(80, 255, 255, 255), 1f) { DashStyle = DashStyle.Dash })
                {
                    int[] marks = { 12, 6, 0, -6, -12 };
                    foreach (int m in marks)
                    {
                        float y = DbToY(m, plot);
                        g.DrawLine(m == 0 ? zeroP : gridP, plot.Left, y, plot.Right, y);
                        string lbl = m > 0 ? "+" + m : m.ToString();
                        g.DrawString(lbl, f, txtB, 4, y - 7);
                    }
                }

                // Smooth response curve across the 10 EQ bands
                PointF[] curvePts = new PointF[10];
                for (int i = 0; i < 10; i++)
                {
                    curvePts[i] = new PointF(GetColumnX(i + 1, plot), DbToY(BandsDb[i], plot));
                }
                using (Pen curvePen = new Pen(_secondary, 2.2f))
                {
                    g.DrawCurve(curvePen, curvePts, 0.35f);
                }

                // Vertical tracks & knobs
                using (Font lblFont = new Font("Segoe UI", 7.5f, FontStyle.Bold))
                using (Font valFont = new Font("Segoe UI", 7f))
                using (StringFormat sf = new StringFormat { Alignment = StringAlignment.Center })
                {
                    for (int i = 0; i < 11; i++)
                    {
                        int cx = GetColumnX(i, plot);
                        float db = (i == 0) ? PreampDb : BandsDb[i - 1];
                        float yVal = DbToY(db, plot);
                        float yZero = DbToY(0f, plot);

                        using (Pen trackPen = new Pen(Color.FromArgb(55, 48, 80), 4f) { StartCap = LineCap.Round, EndCap = LineCap.Round })
                        {
                            g.DrawLine(trackPen, cx, plot.Top, cx, plot.Bottom);
                        }

                        Color col = (i == 0) ? Color.FromArgb(255, 190, 60) : _accent;
                        using (Pen fillPen = new Pen(col, 4f) { StartCap = LineCap.Round, EndCap = LineCap.Round })
                        {
                            g.DrawLine(fillPen, cx, yZero, cx, yVal);
                        }

                        bool active = (i == _dragIndex || i == _hoverIndex);
                        float r = active ? 7f : 5.5f;
                        using (SolidBrush knobB = new SolidBrush(Color.White))
                        using (Pen knobRing = new Pen(col, 2f))
                        {
                            g.FillEllipse(knobB, cx - r, yVal - r, r * 2, r * 2);
                            g.DrawEllipse(knobRing, cx - r, yVal - r, r * 2, r * 2);
                        }

                        string name = (i == 0) ? "Pre" : AudioEffectsService.BandLabels[i - 1];
                        using (SolidBrush nb = new SolidBrush(Color.FromArgb(200, 200, 225)))
                        {
                            g.DrawString(name, lblFont, nb, cx, plot.Bottom + 8, sf);
                        }
                        if (Math.Abs(db) >= 0.5f || active)
                        {
                            string dbStr = db > 0 ? string.Format("+{0:0.#}", db) : string.Format("{0:0.#}", db);
                            using (SolidBrush vb = new SolidBrush(col))
                            {
                                g.DrawString(dbStr, valFont, vb, cx, 5, sf);
                            }
                        }
                    }
                }
            }
        }
    }
}
