using System;
using System.Diagnostics;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using KahoiiMusic.Services;

namespace KahoiiMusic
{
    public class YtmConnectForm : Form
    {
        [DllImport("dwmapi.dll")]
        private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

        private Color _accent = Color.FromArgb(255, 45, 120);
        private Color _secondary = Color.FromArgb(168, 85, 247);
        private bool _dragging = false;
        private Point _dragStart;

        private Label _lblState;
        private Label _lblStats;
        private Button _btnOneClickExt;
        private Button _btnSyncNow;
        private Button _btnDisconnect;
        private TextBox _txtCookie;
        private Button _btnConnectCookie;
        private Label _lblMsg;

        public YtmConnectForm()
        {
            FormBorderStyle = FormBorderStyle.None;
            StartPosition = FormStartPosition.CenterParent;
            Size = new Size(520, 415);
            BackColor = Color.FromArgb(18, 15, 28);
            ForeColor = Color.White;
            DoubleBuffered = true;
            ShowInTaskbar = false;
            KeyPreview = true;

            BuildUi();
            RefreshStatus(YtmSyncService.GetStatus());

            YtmSyncService.StatusChanged += OnYtmStatusChanged;
            FormClosed += (s, e) => YtmSyncService.StatusChanged -= OnYtmStatusChanged;
            KeyDown += (s, e) => { if (e.KeyCode == Keys.Escape) Close(); };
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
            BackColor = ColorExtractorService.Lerp(Color.FromArgb(18, 15, 28), theme.CompactBottom, 0.25f);
            if (_btnOneClickExt != null) _btnOneClickExt.BackColor = _accent;
            Invalidate();
        }

        private void OnYtmStatusChanged(object sender, YtmStatus st)
        {
            if (IsDisposed) return;
            if (InvokeRequired)
            {
                try { BeginInvoke(new Action(() => RefreshStatus(st))); } catch { }
            }
            else
            {
                RefreshStatus(st);
            }
        }

        private void BuildUi()
        {
            Panel hdr = new Panel { Dock = DockStyle.Top, Height = 46, BackColor = Color.Transparent };
            hdr.MouseDown += (s, e) => { if (e.Button == MouseButtons.Left) { _dragging = true; _dragStart = e.Location; } };
            hdr.MouseMove += (s, e) => { if (_dragging) Location = new Point(Location.X + e.X - _dragStart.X, Location.Y + e.Y - _dragStart.Y); };
            hdr.MouseUp += (s, e) => _dragging = false;

            Label lblTitle = new Label
            {
                Text = "Đồng Bộ Toàn Bộ YouTube Music",
                Font = new Font("Segoe UI", 12f, FontStyle.Bold),
                ForeColor = Color.White,
                AutoSize = true,
                Location = new Point(18, 12)
            };
            lblTitle.MouseDown += (s, e) => { if (e.Button == MouseButtons.Left) { _dragging = true; _dragStart = e.Location; } };
            lblTitle.MouseMove += (s, e) => { if (_dragging) Location = new Point(Location.X + e.X - _dragStart.X, Location.Y + e.Y - _dragStart.Y); };
            lblTitle.MouseUp += (s, e) => _dragging = false;

            Button btnClose = new Button
            {
                Text = "✕",
                Size = new Size(30, 30),
                Location = new Point(Width - 40, 8),
                FlatStyle = FlatStyle.Flat,
                BackColor = Color.FromArgb(36, 30, 52),
                ForeColor = Color.White,
                Cursor = Cursors.Hand
            };
            btnClose.FlatAppearance.BorderSize = 0;
            btnClose.Click += (s, e) => Close();
            hdr.Controls.Add(lblTitle);
            hdr.Controls.Add(btnClose);
            Controls.Add(hdr);

            // Status card
            Panel statusCard = new Panel
            {
                Location = new Point(18, 54),
                Size = new Size(Width - 36, 98),
                BackColor = Color.FromArgb(28, 24, 44)
            };

            _lblState = new Label
            {
                Text = "Chưa kết nối tài khoản YouTube Music",
                Font = new Font("Segoe UI", 10.5f, FontStyle.Bold),
                ForeColor = Color.White,
                Location = new Point(14, 12),
                Size = new Size(statusCard.Width - 28, 22)
            };

            _lblStats = new Label
            {
                Text = "Đồng bộ Playlist, Nhạc đã thích (Liked Music), Lịch sử nghe & Đề xuất cá nhân hóa 2 chiều.",
                Font = new Font("Segoe UI", 8.5f),
                ForeColor = Color.FromArgb(190, 190, 215),
                Location = new Point(14, 36),
                Size = new Size(statusCard.Width - 28, 22)
            };

            _btnSyncNow = new Button
            {
                Text = "🔄 Đồng bộ ngay",
                Size = new Size(124, 28),
                Location = new Point(14, 62),
                FlatStyle = FlatStyle.Flat,
                BackColor = Color.FromArgb(52, 42, 82),
                ForeColor = Color.White,
                Font = new Font("Segoe UI", 8.5f, FontStyle.Bold),
                Cursor = Cursors.Hand
            };
            _btnSyncNow.FlatAppearance.BorderSize = 0;
            _btnSyncNow.Click += (s, e) => YtmSyncService.SyncNow();

            _btnDisconnect = new Button
            {
                Text = "Ngắt kết nối",
                Size = new Size(105, 28),
                Location = new Point(146, 62),
                FlatStyle = FlatStyle.Flat,
                BackColor = Color.FromArgb(75, 28, 42),
                ForeColor = Color.White,
                Font = new Font("Segoe UI", 8.5f, FontStyle.Bold),
                Cursor = Cursors.Hand
            };
            _btnDisconnect.FlatAppearance.BorderSize = 0;
            _btnDisconnect.Click += (s, e) => YtmSyncService.Disconnect();

            statusCard.Controls.Add(_lblState);
            statusCard.Controls.Add(_lblStats);
            statusCard.Controls.Add(_btnSyncNow);
            statusCard.Controls.Add(_btnDisconnect);
            Controls.Add(statusCard);

            // Method 1: 1-Click Browser Extension Pairing
            _btnOneClickExt = new Button
            {
                Text = "⚡ Kết nối 1-Click qua Chrome / Edge (KahoiiMusic Extension)",
                Size = new Size(Width - 36, 38),
                Location = new Point(18, 166),
                FlatStyle = FlatStyle.Flat,
                BackColor = _accent,
                ForeColor = Color.White,
                Font = new Font("Segoe UI", 9.5f, FontStyle.Bold),
                Cursor = Cursors.Hand
            };
            _btnOneClickExt.FlatAppearance.BorderSize = 0;
            _btnOneClickExt.Click += (s, e) =>
            {
                _lblMsg.ForeColor = Color.FromArgb(180, 220, 255);
                _lblMsg.Text = "Đang mở music.youtube.com — tiện ích KahoiiMusic Extension sẽ tự động ghép nối!";
                try
                {
                    Process.Start(new ProcessStartInfo("https://music.youtube.com/?kahoii_pair=1") { UseShellExecute = true });
                }
                catch (Exception ex)
                {
                    _lblMsg.ForeColor = Color.FromArgb(255, 110, 130);
                    _lblMsg.Text = "Không mở được trình duyệt: " + ex.Message;
                }
            };
            Controls.Add(_btnOneClickExt);

            // Method 2: Manual Cookie / Request Headers paste
            Label lblOr = new Label
            {
                Text = "Hoặc dán Cookie / Request Headers từ music.youtube.com (F12 → Network → Copy request headers):",
                Location = new Point(18, 216),
                Size = new Size(Width - 36, 20),
                ForeColor = Color.FromArgb(185, 185, 210),
                Font = new Font("Segoe UI", 8.5f)
            };
            Controls.Add(lblOr);

            _txtCookie = new TextBox
            {
                Location = new Point(18, 240),
                Size = new Size(Width - 36, 92),
                Multiline = true,
                ScrollBars = ScrollBars.Vertical,
                BackColor = Color.FromArgb(28, 24, 42),
                ForeColor = Color.White,
                BorderStyle = BorderStyle.FixedSingle,
                Font = new Font("Consolas", 8.5f)
            };
            Controls.Add(_txtCookie);

            _btnConnectCookie = new Button
            {
                Text = "Kết nối bằng Cookie",
                Size = new Size(160, 32),
                Location = new Point(Width - 178, 342),
                FlatStyle = FlatStyle.Flat,
                BackColor = Color.FromArgb(52, 42, 82),
                ForeColor = Color.White,
                Font = new Font("Segoe UI", 9f, FontStyle.Bold),
                Cursor = Cursors.Hand
            };
            _btnConnectCookie.FlatAppearance.BorderSize = 0;
            _btnConnectCookie.Click += async (s, e) =>
            {
                string raw = _txtCookie.Text;
                if (string.IsNullOrWhiteSpace(raw))
                {
                    _lblMsg.ForeColor = Color.FromArgb(255, 120, 120);
                    _lblMsg.Text = "Vui lòng dán Cookie hoặc Request Headers của music.youtube.com.";
                    return;
                }
                _btnConnectCookie.Enabled = false;
                _lblMsg.ForeColor = Color.FromArgb(180, 220, 255);
                _lblMsg.Text = "Đang xác thực tài khoản YouTube Music...";
                var res = await YtmSyncService.ConnectWithCookieAsync(raw);
                _btnConnectCookie.Enabled = true;
                if (res != null && res.success)
                {
                    _txtCookie.Clear();
                    _lblMsg.ForeColor = Color.FromArgb(120, 240, 170);
                    _lblMsg.Text = "Kết nối thành công! Đang đồng bộ thư viện YouTube Music.";
                }
                else
                {
                    _lblMsg.ForeColor = Color.FromArgb(255, 110, 130);
                    _lblMsg.Text = res?.error ?? "Kết nối thất bại.";
                }
            };
            Controls.Add(_btnConnectCookie);

            _lblMsg = new Label
            {
                Location = new Point(18, 344),
                Size = new Size(Width - 208, 54),
                ForeColor = Color.FromArgb(180, 200, 225),
                Font = new Font("Segoe UI", 8.5f)
            };
            Controls.Add(_lblMsg);
        }

        private void RefreshStatus(YtmStatus st)
        {
            if (st == null) st = new YtmStatus();
            if (st.isConnected)
            {
                _lblState.Text = "🟢 Đã kết nối: " + (string.IsNullOrWhiteSpace(st.accountName) ? "YouTube Music" : st.accountName);
                string sub = !string.IsNullOrWhiteSpace(st.message)
                    ? st.message
                    : string.Format("{0} bài thích • {1} playlist đã đồng bộ", st.likedCount, st.playlistCount);
                _lblStats.Text = sub;
                _btnSyncNow.Visible = true;
                _btnSyncNow.Enabled = !st.isSyncing;
                _btnDisconnect.Visible = true;
            }
            else
            {
                _lblState.Text = "⚪ Chưa kết nối tài khoản YouTube Music";
                _lblStats.Text = "Đồng bộ Playlist, Nhạc đã thích (Liked Music), Lịch sử & Đề xuất cá nhân hóa 2 chiều.";
                _btnSyncNow.Visible = false;
                _btnDisconnect.Visible = false;
            }
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            base.OnPaint(e);
            using (Pen p = new Pen(Color.FromArgb(130, _secondary), 1.4f))
            {
                e.Graphics.DrawRectangle(p, 0, 0, Width - 1, Height - 1);
            }
        }
    }
}
