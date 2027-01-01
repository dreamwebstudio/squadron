// The windows the widgets live in: on the desktop, behind everything else, where the person put them.

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using Forms = System.Windows.Forms;

namespace SquadronWidgets
{
    /// What is remembered: which widgets are on, where they are, and the few choices in the menu.
    public class Saved
    {
        public class One { public bool On { get; set; } public bool Placed { get; set; } public int X { get; set; } public int Y { get; set; } }
        public Dictionary<string, One> Widgets { get; set; }
        public double Size { get; set; }
        public bool Locked { get; set; }
        public bool Front { get; set; }
        public Saved() { Widgets = new Dictionary<string, One>(); Size = 1; }

        static string Name { get { return Path.Combine(Places.Settings, "widgets.json"); } }

        public static Saved Load()
        {
            try { Saved s = new JavaScriptSerializer().Deserialize<Saved>(File.ReadAllText(Name)); if (s != null && s.Widgets != null && s.Size >= .5 && s.Size <= 3) return s; } catch (Exception) { }
            return new Saved();
        }
        public void Keep()
        {
            try { Directory.CreateDirectory(Places.Settings); string fresh = Name + ".new"; File.WriteAllText(fresh, new JavaScriptSerializer().Serialize(this)); if (File.Exists(Name)) File.Replace(fresh, Name, null); else File.Move(fresh, Name); } catch (Exception) { }
        }
    }

    class Pane : Window
    {
        public readonly Widget Widget;
        readonly Program app;
        public IntPtr Handle;
        Win.Point grabbed; Win.Rect start; bool held, moved;

        public Pane(Widget widget, Program app)
        {
            Widget = widget; this.app = app; Title = widget.Title;
            WindowStyle = WindowStyle.None; AllowsTransparency = true; Background = System.Windows.Media.Brushes.Transparent; ResizeMode = ResizeMode.NoResize;
            ShowInTaskbar = false; ShowActivated = false; SizeToContent = SizeToContent.WidthAndHeight; WindowStartupLocation = WindowStartupLocation.Manual;
            Left = Top = 0; Opacity = 0; Content = widget; Fit();
        }

        public void Fit() { Widget.LayoutTransform = new ScaleTransform(app.Saved.Size, app.Saved.Size); }

        protected override void OnSourceInitialized(EventArgs e)
        {
            base.OnSourceInitialized(e);
            Handle = new WindowInteropHelper(this).Handle;
            // No button on the taskbar or in Alt+Tab, and it never takes the keyboard.
            Win.SetLong(Handle, -20, new IntPtr(Win.GetLong(Handle, -20).ToInt64() | 0x80 | 0x08000000));
            // It belongs to the desktop, so "Show desktop" leaves it there.
            Win.SetLong(Handle, -8, Win.FindWindow("Progman", null));
            HwndSource.FromHwnd(Handle).AddHook(Hook);
        }

        IntPtr Hook(IntPtr h, int message, IntPtr w, IntPtr l, ref bool done)
        {
            if (message == 0x46 && !app.Saved.Front) // about to move or change its place in the pile
            {
                Win.Pos p = (Win.Pos)System.Runtime.InteropServices.Marshal.PtrToStructure(l, typeof(Win.Pos));
                p.After = new IntPtr(1); p.Flags &= ~4;
                System.Runtime.InteropServices.Marshal.StructureToPtr(p, l, false);
            }
            return IntPtr.Zero;
        }

        public void Put(int x, int y) { Win.SetWindowPos(Handle, app.Saved.Front ? new IntPtr(-1) : new IntPtr(1), x, y, 0, 0, 1 | 16); }
        public Win.Rect Where { get { Win.Rect r; Win.GetWindowRect(Handle, out r); return r; } }

        /// Something else may lie on top of all of it. Then there is no need to draw.
        public bool Seen
        {
            get
            {
                if (!IsVisible) return false;
                Win.Rect r = Where; int w = r.R - r.L, h = r.B - r.T;
                foreach (double x in new[] { .5, .12, .88 }) foreach (double y in new[] { .6, .1, .92 })
                    if (Win.WindowFromPoint(new Win.Point { X = r.L + (int)(w * x), Y = r.T + (int)(h * y) }) == Handle) return true;
                return false;
            }
        }

        protected override void OnMouseLeftButtonDown(MouseButtonEventArgs e)
        {
            Win.GetCursorPos(out grabbed); start = Where; held = true; moved = false; CaptureMouse();
        }
        protected override void OnMouseMove(MouseEventArgs e)
        {
            Win.Point p;
            if (!held || app.Saved.Locked || !Win.GetCursorPos(out p)) return;
            int dx = p.X - grabbed.X, dy = p.Y - grabbed.Y;
            if (!moved && Math.Abs(dx) + Math.Abs(dy) < 6) return;
            moved = true;
            Win.Point to = app.Snap(this, start.L + dx, start.T + dy);
            Put(to.X, to.Y);
        }
        protected override void OnMouseLeftButtonUp(MouseButtonEventArgs e)
        {
            if (!held) return;
            held = false; ReleaseMouseCapture();
            if (moved) app.Remember(this);
            else app.OpenSquadron();
        }
        protected override void OnMouseRightButtonUp(MouseButtonEventArgs e) { app.Menu(this).Show(Forms.Cursor.Position); }
        protected override void OnClosing(System.ComponentModel.CancelEventArgs e) { if (!app.Ending) { e.Cancel = true; Hide(); } base.OnClosing(e); }
    }

    class Program
    {
        public Saved Saved = Saved.Load();
        public bool Ending;
        readonly List<Pane> panes = new List<Pane>();
        /// The widgets that are in sight now. The others stand still, and draw nothing at all.
        HashSet<Pane> seen = new HashSet<Pane>();
        readonly Application life = new Application();
        Feed feed; Forms.NotifyIcon tray; string worn = "";

        static List<Widget> All()
        {
            return new List<Widget> { new ClockWidget(), new AgentsWidget(), new ComputerWidget(), new DrivesWidget(), new RunningWidget(), new TokensWidget(), new ToolWidget("Claude", "Claude Code", 2, 4), new ToolWidget("ChatGPT", "ChatGPT", 1, 2) };
        }

        [STAThread]
        static void Main(string[] args)
        {
            if (args.Length > 1 && args[0] == "--pictures") { Pictures(args[1], args.Contains("demo"), args.Contains("quiet")); return; }
            // One set of widgets for each person. Squadron looks for this same name to see if they are on, and to end them.
            bool first;
            using (EventWaitHandle end = new EventWaitHandle(false, EventResetMode.ManualReset, "SquadronWidgets" + Environment.GetEnvironmentVariable("SQUADRON_PORT"), out first))
                if (first) new Program().Run(end);
        }

        void End() { Ending = true; life.Shutdown(); }

        void Run(EventWaitHandle end)
        {
            ThreadPool.RegisterWaitForSingleObject(end, delegate { life.Dispatcher.BeginInvoke(new Action(End)); }, null, -1, true);
            life.ShutdownMode = ShutdownMode.OnExplicitShutdown;
            // See-through windows are put together in memory anyway, so the graphics card would only be a detour.
            RenderOptions.ProcessRenderMode = RenderMode.SoftwareOnly;
            // One widget that fails to draw must not take the others along.
            life.DispatcherUnhandledException += delegate(object o, DispatcherUnhandledExceptionEventArgs e) { e.Handled = true; };
            feed = new Feed(life.Dispatcher);
            foreach (Widget w in All())
            {
                w.Feed = feed;
                if (!Saved.Widgets.ContainsKey(w.Key)) Saved.Widgets[w.Key] = new Saved.One { On = true };
                panes.Add(new Pane(w, this));
            }
            feed.Watched = delegate { return seen.Count > 0; };
            feed.Changed += Fresh;
            tray = new Forms.NotifyIcon { Text = "Squadron widgets", Visible = true };
            try { tray.Icon = Icon.ExtractAssociatedIcon(System.Reflection.Assembly.GetExecutingAssembly().Location); } catch (Exception) { tray.Icon = SystemIcons.Application; }
            tray.ContextMenuStrip = Menu(null);
            tray.MouseUp += delegate(object o, Forms.MouseEventArgs e) { if (e.Button == Forms.MouseButtons.Left) OpenSquadron(); };
            foreach (Pane p in panes) if (Saved.Widgets[p.Widget.Key].On) p.Show();
            life.Dispatcher.BeginInvoke(DispatcherPriority.ApplicationIdle, new Action(delegate { Arrange(false); foreach (Pane p in panes) p.Opacity = 1; }));

            // Movement, about 10 pictures a second, only for what can be seen
            int beat = 0;
            DispatcherTimer timer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(100) };
            timer.Tick += delegate
            {
                bool second = beat++ % 10 == 0;
                if (second) Notice();
                foreach (Pane p in seen) if (p.Widget.Moves || (second && p.Widget.Ticks)) p.Widget.InvalidateVisual();
            };
            timer.Start();
            feed.Start();
            life.Run();
            tray.Visible = false; tray.Dispose();
        }

        /// Once a second: which widgets are not covered by a window. One that comes back draws what it missed.
        void Notice()
        {
            HashSet<Pane> before = seen;
            seen = new HashSet<Pane>(Win.FullScreen() ? new Pane[0] : panes.Where(p => p.Seen));
            foreach (Pane p in seen) if (!before.Contains(p)) p.Widget.InvalidateVisual();
            bool counts = seen.Any(p => p.Widget is TokensWidget);
            if ((before.Count == 0 && seen.Count > 0) || (counts && !feed.Counts)) feed.Hurry.Set();
            feed.Counts = counts;
        }

        void Fresh()
        {
            if (worn != feed.Now.Theme) Look.Wear(worn = feed.Now.Theme);
            foreach (Pane p in panes) { p.Widget.Learn(); if (seen.Contains(p)) p.Widget.InvalidateVisual(); }
        }

        /// Gives every widget without a place the first free spot: down from the top right corner, then further to the left.
        void Arrange(bool again)
        {
            const int gap = 16;
            Rectangle area = Forms.Screen.PrimaryScreen.WorkingArea;
            List<Rectangle> taken = new List<Rectangle>(); List<Pane> homeless = new List<Pane>();
            foreach (Pane p in panes.Where(p => p.IsVisible))
            {
                p.UpdateLayout();
                Saved.One one = Saved.Widgets[p.Widget.Key]; Win.Rect r = p.Where; Rectangle at = new Rectangle(one.X, one.Y, r.R - r.L, r.B - r.T);
                Rectangle heart = Rectangle.Inflate(at, -at.Width / 4, -at.Height / 4);
                if (again || !one.Placed || !Forms.Screen.AllScreens.Any(s => s.WorkingArea.IntersectsWith(heart))) { homeless.Add(p); continue; }
                p.Put(at.X, at.Y); taken.Add(at);
            }
            foreach (Pane p in homeless)
            {
                Win.Rect r = p.Where; Rectangle at = new Rectangle(area.Right - gap - (r.R - r.L), area.Top + gap, r.R - r.L, r.B - r.T); bool free = false;
                for (int x = at.X; x >= area.Left + gap && !free; x -= 4)
                    for (int y = area.Top + gap; y + at.Height <= area.Bottom - gap && !free; y += 4)
                        if (!taken.Any(o => Rectangle.Inflate(o, gap - 1, gap - 1).IntersectsWith(new Rectangle(x, y, at.Width, at.Height)))) { at.X = x; at.Y = y; free = true; }
                Saved.One one = Saved.Widgets[p.Widget.Key]; one.X = at.X; one.Y = at.Y; one.Placed = true;
                p.Put(at.X, at.Y); taken.Add(at);
            }
            Saved.Keep();
        }

        /// Sticks to the edges of the screen and of the other widgets when it comes close.
        public Win.Point Snap(Pane me, int x, int y)
        {
            Win.Rect r = me.Where; int w = r.R - r.L, h = r.B - r.T; const int near = 12, gap = 16;
            Rectangle a = Forms.Screen.FromRectangle(new Rectangle(x, y, w, h)).WorkingArea;
            List<int> xs = new List<int> { a.Left + gap, a.Right - gap - w }, ys = new List<int> { a.Top + gap, a.Bottom - gap - h };
            foreach (Pane p in panes.Where(p => p != me && p.IsVisible))
            {
                Win.Rect o = p.Where;
                xs.AddRange(new[] { o.L, o.R - w, o.R + gap, o.L - gap - w }); ys.AddRange(new[] { o.T, o.B - h, o.B + gap, o.T - gap - h });
            }
            int bx = xs.OrderBy(v => Math.Abs(v - x)).First(), by = ys.OrderBy(v => Math.Abs(v - y)).First();
            return new Win.Point { X = Math.Abs(bx - x) <= near ? bx : x, Y = Math.Abs(by - y) <= near ? by : y };
        }

        public void Remember(Pane p) { Win.Rect r = p.Where; Saved.One one = Saved.Widgets[p.Widget.Key]; one.X = r.L; one.Y = r.T; one.Placed = true; Saved.Keep(); }

        public void OpenSquadron()
        {
            if (Places.Squadron == null) return;
            ProcessStartInfo open = new ProcessStartInfo(Places.Squadron) { UseShellExecute = false };
            open.EnvironmentVariables.Remove("SQUADRON_NO_WINDOW");
            try { Process.Start(open).Dispose(); } catch (Exception) { }
        }

        void Turn(Pane p, bool on)
        {
            Saved.Widgets[p.Widget.Key].On = on;
            if (on) { p.Opacity = 1; p.Show(); Arrange(false); p.Widget.InvalidateVisual(); } else p.Hide();
            Saved.Keep();
        }

        const string Run_ = @"Software\Microsoft\Windows\CurrentVersion\Run";
        static bool Starts
        {
            get { using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(Run_)) return k != null && k.GetValue("Squadron Widgets") != null; }
            set { using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.CurrentUser.CreateSubKey(Run_)) { if (value) k.SetValue("Squadron Widgets", "\"" + System.Reflection.Assembly.GetExecutingAssembly().Location + "\""); else k.DeleteValue("Squadron Widgets", false); } }
        }

        /// The same menu for the icon by the clock and for a right click on a widget.
        public Forms.ContextMenuStrip Menu(Pane on)
        {
            Forms.ContextMenuStrip m = new Forms.ContextMenuStrip { Renderer = new Dark(), ForeColor = System.Drawing.Color.FromArgb(244, 246, 249), Font = new Font("Segoe UI", 9.5f), ShowImageMargin = false, ShowCheckMargin = true };
            m.Opening += delegate(object o, System.ComponentModel.CancelEventArgs e) { Fill(m, on); e.Cancel = false; };
            Fill(m, on);
            return m;
        }

        void Fill(Forms.ContextMenuStrip m, Pane on)
        {
            m.Items.Clear();
            Item(m, "Open Squadron Observe", false, OpenSquadron);
            m.Items.Add(new Forms.ToolStripSeparator());
            foreach (Pane pane in panes) { Pane p = pane; Item(m, p.Widget.Title, p.IsVisible, delegate { Turn(p, !p.IsVisible); }); }
            m.Items.Add(new Forms.ToolStripSeparator());
            foreach (KeyValuePair<string, double> size in new Dictionary<string, double> { { "Small", .8 }, { "Normal size", 1 }, { "Large", 1.25 } })
            {
                double s = size.Value;
                Item(m, size.Key, Math.Abs(Saved.Size - s) < .01, delegate { Saved.Size = s; foreach (Pane p in panes) p.Fit(); life.Dispatcher.BeginInvoke(DispatcherPriority.ApplicationIdle, new Action(delegate { Arrange(true); })); });
            }
            m.Items.Add(new Forms.ToolStripSeparator());
            Item(m, "Lock in place", Saved.Locked, delegate { Saved.Locked = !Saved.Locked; Saved.Keep(); });
            Item(m, "In front of windows", Saved.Front, delegate { Saved.Front = !Saved.Front; foreach (Pane p in panes) Win.SetWindowPos(p.Handle, new IntPtr(Saved.Front ? -1 : -2), 0, 0, 0, 0, 1 | 2 | 16); Saved.Keep(); });
            Item(m, "Start with Windows", Starts, delegate { Starts = !Starts; });
            Item(m, "Line them up again", false, delegate { Arrange(true); });
            m.Items.Add(new Forms.ToolStripSeparator());
            if (on != null) Item(m, "Hide " + on.Widget.Title, false, delegate { Turn(on, false); });
            Item(m, "Quit the widgets", false, End);
        }

        static void Item(Forms.ContextMenuStrip m, string text, bool ticked, Action act)
        {
            Forms.ToolStripMenuItem i = new Forms.ToolStripMenuItem(text) { Checked = ticked, ForeColor = System.Drawing.Color.FromArgb(244, 246, 249), Padding = new Forms.Padding(0, 3, 0, 3) };
            i.Click += delegate { act(); }; m.Items.Add(i);
        }

        class Dark : Forms.ToolStripProfessionalRenderer
        {
            static readonly System.Drawing.Color back = System.Drawing.Color.FromArgb(26, 28, 32), over = System.Drawing.Color.FromArgb(48, 52, 60);
            public Dark() { RoundedEdges = false; }
            protected override void OnRenderToolStripBackground(Forms.ToolStripRenderEventArgs e) { e.Graphics.Clear(back); }
            protected override void OnRenderImageMargin(Forms.ToolStripRenderEventArgs e) { }
            protected override void OnRenderToolStripBorder(Forms.ToolStripRenderEventArgs e) { using (System.Drawing.Pen p = new System.Drawing.Pen(over)) e.Graphics.DrawRectangle(p, 0, 0, e.ToolStrip.Width - 1, e.ToolStrip.Height - 1); }
            protected override void OnRenderMenuItemBackground(Forms.ToolStripItemRenderEventArgs e) { using (SolidBrush b = new SolidBrush(e.Item.Selected ? over : back)) e.Graphics.FillRectangle(b, 2, 0, e.Item.Width - 4, e.Item.Height); }
            protected override void OnRenderSeparator(Forms.ToolStripSeparatorRenderEventArgs e) { using (System.Drawing.Pen p = new System.Drawing.Pen(over)) e.Graphics.DrawLine(p, 10, e.Item.Height / 2, e.Item.Width - 10, e.Item.Height / 2); }
            protected override void OnRenderItemCheck(Forms.ToolStripItemImageRenderEventArgs e)
            {
                Rectangle r = e.ImageRectangle; e.Graphics.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
                using (System.Drawing.Pen p = new System.Drawing.Pen(System.Drawing.Color.FromArgb(168, 203, 232), Math.Max(1.6f, r.Width / 9f))) e.Graphics.DrawLines(p, new[] { new PointF(r.X + r.Width * .2f, r.Y + r.Height * .52f), new PointF(r.X + r.Width * .43f, r.Y + r.Height * .74f), new PointF(r.X + r.Width * .82f, r.Y + r.Height * .28f) });
            }
        }

        /// Draws every widget into a picture file, for tests and for the guide.
        static void Pictures(string folder, bool demo, bool quiet)
        {
            Feed feed = new Feed(Dispatcher.CurrentDispatcher);
            State s = demo ? Demo.Make(quiet) : null;
            for (int i = 0; s == null && i < 5; i++) { try { s = feed.Ask(); } catch (Exception) { Thread.Sleep(500); } }
            feed.Now = s ?? new State(); Look.Wear(feed.Now.Theme); Look.Dip = 2; Clock.Fixed = 12.4;
            Random dice = new Random(4); double at = 40; for (int i = 0; i < 60; i++) feed.CpuPast.Add(at = Math.Max(12, Math.Min(96, at + dice.Next(-14, 15))));
            Directory.CreateDirectory(folder);
            foreach (Widget w in All())
            {
                w.Feed = feed; w.Learn();
                w.Measure(new System.Windows.Size(999, 999)); w.Arrange(new Rect(0, 0, w.Width, w.Height)); w.UpdateLayout();
                RenderTargetBitmap b = new RenderTargetBitmap((int)(w.Width * 2), (int)(w.Height * 2), 192, 192, PixelFormats.Pbgra32); b.Render(w);
                PngBitmapEncoder png = new PngBitmapEncoder(); png.Frames.Add(BitmapFrame.Create(b));
                using (FileStream f = File.Create(Path.Combine(folder, w.Key + ".png"))) png.Save(f);
            }
        }
    }

    /// Made-up agents, so pictures never show anybody's real work.
    static class Demo
    {
        public static State Make(bool quiet)
        {
            State s = new State { Live = true, Cpu = quiet ? 4 : 63, Threads = 16, MemoryUsed = 22e9, MemoryTotal = 34.4e9, Card = 18, CardTemp = 46, Room = quiet ? 12 : 3, RoomEnds = "memory" };
            s.Limits["usage"] = 80; s.Limits["cpu"] = 95;
            if (!quiet)
            {
                string[] names = { "Checkout page", "Login bug", "Speed up search", "Write the guide", "Weekly report" }, kinds = { "edit", "you", "run", "think", "wait" }, doing = { "Editing checkout.ts", "Waiting for you", "Running the tests", "Thinking about the next step", "Waiting for a job" };
                int[] done = { 66, 40, 85, -1, 20 };
                for (int i = 0; i < 5; i++)
                {
                    s.Agents.Add(new Agent { Id = "a" + i, Session = "a" + i, Lead = true, Name = names[i], Kind = kinds[i], Doing = doing[i], Percent = done[i], Tool = i == 3 ? "ChatGPT" : "Claude", Last = 9 - i });
                    for (int k = 0; k < new[] { 5, 0, 3, 0, 2 }[i]; k++) s.Agents.Add(new Agent { Id = "h" + i + k, Session = "a" + i, Kind = k == 2 ? "wait" : "run", Name = "Helper", Tool = i == 3 ? "ChatGPT" : "Claude" });
                }
            }
            s.Docker = "on"; string[] apps = { "Chrome", "VS Code", "Rust builds", "Claude" }, boxes = { "shop-database", "shop-web", "search", "mail" };
            for (int i = 0; i < 4; i++) { s.Apps.Add(new Load { Name = apps[i], Icon = Icons.Of(new[] { "chrome", "Code", "rustc", "claude" }[i]), Cpu = new[] { 6.2, 3.1, quiet ? 0 : 31, 1.4 }[i], Memory = new[] { 5.2e9, 3.4e9, 1.9e9, 1.2e9 }[i] }); s.Boxes.Add(new Load { Name = boxes[i], Icon = Icons.Of("Docker Desktop"), Cpu = new[] { 2.4, 1.1, .3, 0 }[i], Memory = new[] { 1.6e9, 7e8, 4.1e8, 3e7 }[i] }); }
            s.Tokens = new Tokens { Ready = true, Percent = 100 }; s.Paid = 120;
            foreach (double d in new double[] { 6, 9, 4, 0, 0, 12, 15, 11, 8, 14, 3, 0, 16, 21, 18, 12, 9, 0, 2, 19, 24, 17, 22, 13, 5, 0, 20, 26, 23, 18 }) s.Tokens.Days.Add(d);
            for (int i = 0; i < 3; i++) { double k = new[] { 1, 6.1, 19.3 }[i]; if (quiet && i == 0) continue; s.Tokens.Spans[i].Add(new Spent { Tool = "Claude", Tokens = 24.6e6 * k, Cost = 15.8 * k }); s.Tokens.Spans[i].Add(new Spent { Tool = "ChatGPT", Tokens = 5.2e6 * k, Cost = 2.2 * k }); }
            double now = Clock.Ms;
            s.Usages.Add(new Usage { Tool = "Claude", Window = "5 hours", Used = quiet ? 0 : 86, Resets = now + 95 * 6e4 }); s.Usages.Add(new Usage { Tool = "Claude", Window = "weekly", Used = 43, Resets = now + 3.1 * 864e5 }); s.Usages.Add(new Usage { Tool = "ChatGPT", Window = "weekly", Used = 12, Resets = now + 5 * 864e5 });
            s.Drives.Add(new Drive { Letter = "C", Label = "Windows", Free = 402e9, Total = 1e12 }); s.Drives.Add(new Drive { Letter = "D", Label = "Projects", Free = 1.4e12, Total = 2e12 });
            return s;
        }
    }
}
