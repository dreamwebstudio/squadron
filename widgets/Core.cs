// Squadron's desktop widgets: small windows that lie on the desktop, behind everything else.
//
// They ask the Squadron on this computer for what it already knows, and nothing else. All widgets share one program
// and one question every few seconds. Built with the compiler that comes with Windows, so there is nothing to install.

using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Net;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Runtime.Versioning;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows;
using System.Windows.Media;
using System.Windows.Threading;

[assembly: AssemblyTitle("Squadron Widgets")]
[assembly: AssemblyProduct("Squadron Widgets")]
[assembly: AssemblyCompany("DreamWeb Studio")]
[assembly: AssemblyVersion("0.1.0.0")]
[assembly: TargetFramework(".NETFramework,Version=v4.8", FrameworkDisplayName = ".NET Framework 4.8")]

namespace SquadronWidgets
{
    static class Win
    {
        [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
        [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; }
        [StructLayout(LayoutKind.Sequential)] public struct Pos { public IntPtr Hwnd, After; public int X, Y, W, H, Flags; }
        [DllImport("user32.dll")] public static extern bool GetCursorPos(out Point p);
        [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r);
        [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, int flags);
        [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point p);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string cls, string name);
        [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] public static extern IntPtr GetLong(IntPtr h, int i);
        [DllImport("user32.dll", EntryPoint = "SetWindowLongPtrW")] public static extern IntPtr SetLong(IntPtr h, int i, IntPtr v);
        [DllImport("shell32.dll")] public static extern int SHQueryUserNotificationState(out int state);

        /// A game, a film or a presentation fills the screen.
        public static bool FullScreen()
        {
            int s;
            return SHQueryUserNotificationState(out s) == 0 && (s == 2 || s == 3 || s == 4);
        }
    }

    class Agent
    {
        public string Id, Name, Kind, Doing, Tool, App, Session;
        public bool Lead;
        public int Percent = -1;
        public double Last;
        public bool Working { get { return Kind != "done" && Kind != "you" && Kind != "idle"; } }
        public bool Open { get { return Kind != "done"; } }
        public int Order { get { return Kind == "you" ? 0 : Kind == "stuck" ? 1 : Kind == "wait" ? 3 : Kind == "idle" ? 4 : Kind == "done" ? 5 : 2; } }
    }

    class Usage { public string Tool, Window; public double Used, Resets, Saved; }
    class Drive { public string Letter, Label; public double Free, Total; }
    /// An app or a container, with its part of the whole computer. Below zero: Windows does not say.
    class Load { public string Name; public ImageSource Icon; public double Cpu = -1, Memory = -1; }

    /// The tokens of one tool or of all, and what they would have cost on the API.
    class Spent { public string Tool; public double Tokens, Cost; }
    class Tokens
    {
        public bool Ready; public int Percent;
        /// Today, 7 days and 30 days
        public List<Spent>[] Spans = { new List<Spent>(), new List<Spent>(), new List<Spent>() };
        public List<double> Days = new List<double>();
    }

    class State
    {
        public Tokens Tokens;
        public double Paid;
        public bool Live;
        public string Theme = "graphite";
        public List<Agent> Agents = new List<Agent>();
        public List<Usage> Usages = new List<Usage>();
        public List<Drive> Drives = new List<Drive>();
        public List<Load> Apps = new List<Load>(), Boxes = new List<Load>();
        public string Docker = "";
        public double Cpu, MemoryUsed, MemoryTotal, Card = -1, CardTemp = -1, Room = -1;
        public string RoomEnds = "";
        public int Threads;
        public Dictionary<string, double> Limits = new Dictionary<string, double>();

        public bool Past(string limit, double value)
        {
            double n;
            return Limits.TryGetValue(limit, out n) && n > 0 && value >= n;
        }
    }

    /// Asks Squadron, on a thread of its own, and keeps the last answer.
    class Feed
    {
        public State Now = new State();
        public readonly List<double> CpuPast = new List<double>();
        public event Action Changed;
        public Func<bool> Watched = delegate { return true; };
        /// Ends the wait, for when a widget comes back into sight.
        public readonly AutoResetEvent Hurry = new AutoResetEvent(false);
        readonly Dispatcher ui;
        string known = "";
        /// Only asked for while the Tokens widget can be seen.
        public volatile bool Counts = true;
        Tokens tokens; DateTime counted = DateTime.MinValue;
        DateTime woken = DateTime.MinValue;

        public Feed(Dispatcher ui) { this.ui = ui; }

        public void Start()
        {
            Thread t = new Thread(Loop);
            t.IsBackground = true;
            t.Start();
        }

        void Loop()
        {
            int missed = 0;
            while (true)
            {
                State s = null;
                try { s = Ask(); } catch (Exception) { }
                missed = s == null ? missed + 1 : 0;
                if (missed >= 4) Wake();
                // One missed answer is not worth a blank widget.
                if (s != null || missed >= 4) Set(s ?? new State { Theme = Now.Theme });
                bool watched = true;
                try { watched = (bool)ui.Invoke(Watched); } catch (Exception) { return; }
                Hurry.WaitOne(watched ? 3000 : 20000);
            }
        }

        public void Set(State s)
        {
            ui.BeginInvoke(new Action(delegate
            {
                Now = s;
                if (s.Live) CpuPast.Add(s.Cpu);
                if (CpuPast.Count > 60) CpuPast.RemoveAt(0);
                if (Changed != null) Changed();
            }));
        }

        public State Ask()
        {
            string file = Path.Combine(Places.Settings, "running.txt");
            string[] parts = File.ReadAllText(file).Trim().Split(' ');
            int port;
            if (parts.Length != 2 || !int.TryParse(parts[0], out port)) return null;
            string at = "http://127.0.0.1:" + port;
            // The token only goes to a Squadron, never to another program that took its port.
            if (known != parts[1])
            {
                if (!Get(at + "/hook", null).Contains("Report to Squadron")) return null;
                known = parts[1];
            }
            State s;
            try { s = Read(Get(at + "/api/state", parts[1])); }
            catch (Exception) { known = ""; throw; }
            if (Counts && (DateTime.UtcNow - counted).TotalSeconds > (tokens != null && tokens.Ready ? 60 : 5))
            {
                counted = DateTime.UtcNow;
                try { tokens = Count(Get(at + "/api/tokens?offset=" + (int)TimeZoneInfo.Local.GetUtcOffset(DateTime.Now).TotalMinutes, parts[1])); } catch (Exception) { }
            }
            if (s != null) s.Tokens = tokens;
            return s;
        }

        static string Get(string url, string token)
        {
            HttpWebRequest r = (HttpWebRequest)WebRequest.Create(url);
            r.Proxy = null; r.Timeout = 6000; r.ReadWriteTimeout = 6000; r.AllowAutoRedirect = false;
            if (token != null) r.Headers["X-Squadron"] = token;
            using (WebResponse a = r.GetResponse())
            using (StreamReader text = new StreamReader(a.GetResponseStream(), Encoding.UTF8)) return text.ReadToEnd();
        }

        /// Squadron ends itself when nobody looks at it, so the widgets start it again, without its window.
        void Wake()
        {
            if ((DateTime.UtcNow - woken).TotalSeconds < 60 || Places.Squadron == null) return;
            woken = DateTime.UtcNow;
            try
            {
                ProcessStartInfo p = new ProcessStartInfo(Places.Squadron);
                p.UseShellExecute = false;
                p.EnvironmentVariables["SQUADRON_NO_WINDOW"] = "1";
                Process.Start(p).Dispose();
            }
            catch (Exception) { }
        }

        static object Of(object o, params string[] path)
        {
            foreach (string key in path)
            {
                Dictionary<string, object> d = o as Dictionary<string, object>;
                if (d == null || !d.TryGetValue(key, out o)) return null;
            }
            return o;
        }
        static double Number(object o, double none)
        {
            try { return o == null || o is string || o is bool ? none : Convert.ToDouble(o, CultureInfo.InvariantCulture); } catch (Exception) { return none; }
        }
        static string Text(object o) { return o as string ?? ""; }
        static IEnumerable<object> List(object o)
        {
            IEnumerable list = o as IEnumerable;
            return list == null || o is string ? new object[0] : list.Cast<object>();
        }

        static Tokens Count(string json)
        {
            object d = new JavaScriptSerializer { MaxJsonLength = 1 << 20 }.DeserializeObject(json);
            Tokens t = new Tokens { Ready = Of(d, "ready") is bool && (bool)Of(d, "ready"), Percent = (int)Number(Of(d, "percent"), 0) };
            int i = 0;
            foreach (object span in List(Of(d, "spans")).Take(3))
            {
                foreach (object x in List(span)) t.Spans[i].Add(new Spent { Tool = Text(Of(x, "name")), Cost = Number(Of(x, "cost"), 0), Tokens = Number(Of(x, "input"), 0) + Number(Of(x, "written"), 0) + Number(Of(x, "cached"), 0) + Number(Of(x, "output"), 0) });
                i++;
            }
            foreach (object day in List(Of(d, "days"))) t.Days.Add(Number(day, 0));
            return t;
        }

        public static State Read(string json)
        {
            JavaScriptSerializer reader = new JavaScriptSerializer();
            reader.MaxJsonLength = 32 << 20;
            object d = reader.DeserializeObject(json);
            State s = new State();
            s.Live = Of(d, "pc") != null;
            if (!s.Live) return null;
            string theme = Text(Of(d, "settings", "theme"));
            if (theme != "") s.Theme = theme;
            s.Paid = Number(Of(d, "settings", "paid"), 0);
            Dictionary<string, object> limits = Of(d, "settings", "limits") as Dictionary<string, object>;
            if (limits != null) foreach (KeyValuePair<string, object> l in limits) s.Limits[l.Key] = Number(l.Value, 0);
            foreach (object a in List(Of(d, "team", "agents")).Concat(List(Of(d, "team", "reported"))))
            {
                Agent x = new Agent();
                x.Id = Text(Of(a, "id")); x.Session = Text(Of(a, "sid")); x.Name = Text(Of(a, "name")); x.Kind = Text(Of(a, "k")); x.Doing = Text(Of(a, "w"));
                x.App = Text(Of(a, "app")); x.Lead = Of(a, "lead") is bool && (bool)Of(a, "lead"); x.Last = Number(Of(a, "last"), 0);
                x.Tool = Text(Of(a, "agent")); if (x.Tool == "") x.Tool = "Claude";
                string file = Text(Of(a, "file")); if (file != "" && (x.Kind == "edit" || x.Kind == "read")) x.Doing += " " + file;
                if (Number(Of(a, "plan", "total"), 0) > 0) x.Percent = (int)Number(Of(a, "plan", "percent"), -1);
                s.Agents.Add(x);
            }
            foreach (object u in List(Of(d, "usage")))
                if (Text(Of(u, "tool")) != "") s.Usages.Add(new Usage { Tool = Text(Of(u, "tool")), Window = Text(Of(u, "window")), Used = Number(Of(u, "used"), 0), Resets = Number(Of(u, "resets_at"), 0), Saved = Number(Of(u, "last"), 0) });
            foreach (object v in List(Of(d, "pc", "drives")))
                s.Drives.Add(new Drive { Letter = Text(Of(v, "name")).TrimEnd('\\', ':'), Label = Text(Of(v, "label")), Free = Number(Of(v, "free"), 0), Total = Math.Max(1, Number(Of(v, "total"), 1)) });
            s.Cpu = Number(Of(d, "pc", "cpu"), 0); s.Threads = (int)Number(Of(d, "pc", "threads"), 0);
            s.MemoryUsed = Number(Of(d, "pc", "memory_used"), 0); s.MemoryTotal = Math.Max(1, Number(Of(d, "pc", "memory_total"), 1));
            Running(d, s);
            s.Card = Number(Of(d, "sensors", "card", "use"), -1); s.CardTemp = Number(Of(d, "sensors", "card", "temp"), -1);
            if (Of(d, "room", "ready") is bool && (bool)Of(d, "room", "ready")) { s.Room = Number(Of(d, "room", "more"), -1); s.RoomEnds = Text(Of(d, "room", "first")); }
            return s;
        }

        static readonly Dictionary<string, string> friendly = new Dictionary<string, string> { { "MsMpEng", "Windows Defender" }, { "msedge", "Edge" }, { "chrome", "Chrome" }, { "node", "Node" }, { "Code", "VS Code" }, { "explorer", "File Explorer" }, { "claude", "Claude" }, { "com.docker.backend", "Docker Desktop" }, { "steam", "Steam" }, { "rustc", "Rust builds" } };

        /// The apps and containers that use the most, whichever of the two it is.
        static void Running(object d, State s)
        {
            foreach (object a in List(Of(d, "pc", "by_cpu")).Concat(List(Of(d, "pc", "by_memory"))))
            {
                string name = Text(Of(a, "name")), known;
                if (friendly.TryGetValue(name, out known)) name = known;
                bool hides = name == "vmmemWSL"; if (hides) name = "Linux and Docker";
                if (s.Apps.Any(x => x.Name == name)) continue;
                s.Apps.Add(new Load { Name = name, Icon = Icons.Of(Text(Of(a, "name"))), Cpu = hides ? -1 : Number(Of(a, "cpu"), -1), Memory = Number(Of(a, "memory_mb"), -1) * 1048576 });
            }
            s.Docker = Text(Of(d, "docker", "status"));
            // Windows keeps the load of Docker's own machine to itself, so this is what is left over.
            double hidden = Number(Of(d, "pc", "hidden_cpu"), 0);
            if (hidden >= 1) s.Apps.Add(new Load { Name = s.Docker == "missing" ? "Windows and short tasks" : "Docker and Windows", Icon = Icons.Windows, Cpu = hidden });
            foreach (object c in List(Of(d, "docker", "containers")))
                if (Of(c, "running") is bool && (bool)Of(c, "running"))
                    s.Boxes.Add(new Load { Name = Text(Of(c, "name")), Icon = Icons.Of("Docker Desktop"), Cpu = Number(Of(c, "cpu"), 0) / Math.Max(1, s.Threads), Memory = Number(Of(c, "memory_mb"), 0) * 1048576 });
            Func<Load, double> most = x => Math.Max(x.Cpu, 100 * x.Memory / s.MemoryTotal);
            s.Apps = s.Apps.OrderByDescending(most).ToList(); s.Boxes = s.Boxes.OrderByDescending(most).ToList();
        }
    }

    /// The icon that a program itself has, taken from its file once. Programs that keep theirs hidden get none.
    static class Icons
    {
        static readonly Dictionary<string, ImageSource> known = new Dictionary<string, ImageSource>();
        static readonly Dictionary<string, DateTime> tried = new Dictionary<string, DateTime>();

        public static ImageSource Of(string process)
        {
            lock (known)
            {
                ImageSource icon; DateTime last;
                if (known.TryGetValue(process, out icon)) return icon;
                if (tried.TryGetValue(process, out last) && (DateTime.UtcNow - last).TotalMinutes < 5) return null;
                tried[process] = DateTime.UtcNow;
                try
                {
                    string file = Program(process);
                    if (file == null) return null;
                    using (System.Drawing.Icon found = System.Drawing.Icon.ExtractAssociatedIcon(file))
                    {
                        icon = System.Windows.Interop.Imaging.CreateBitmapSourceFromHIcon(found.Handle, Int32Rect.Empty, System.Windows.Media.Imaging.BitmapSizeOptions.FromEmptyOptions());
                        icon.Freeze();
                        return known[process] = icon;
                    }
                }
                catch (Exception) { return null; }
            }
        }

        /// Four squares, for what Windows does itself.
        public static readonly ImageSource Windows = Squares();
        static ImageSource Squares()
        {
            GeometryGroup four = new GeometryGroup();
            foreach (Rect r in new[] { new Rect(1, 1, 8, 8), new Rect(11, 1, 8, 8), new Rect(1, 11, 8, 8), new Rect(11, 11, 8, 8) }) four.Children.Add(new RectangleGeometry(r));
            DrawingGroup all = new DrawingGroup();
            all.Children.Add(new GeometryDrawing(Brushes.Transparent, null, new RectangleGeometry(new Rect(0, 0, 20, 20))));
            all.Children.Add(new GeometryDrawing(new SolidColorBrush(Color.FromRgb(0x2b, 0xa7, 0xf0)), null, four));
            DrawingImage image = new DrawingImage(all); image.Freeze();
            return image;
        }

        static string Program(string process)
        {
            string system = Environment.GetFolderPath(Environment.SpecialFolder.System), programs = Environment.GetEnvironmentVariable("ProgramW6432") ?? Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
            string[] usual;
            switch (process)
            {
                case "vmmemWSL": usual = new[] { Path.Combine(programs, @"WSL\wsl.exe"), Path.Combine(system, "wsl.exe") }; break;
                case "MsMpEng": usual = new[] { Path.Combine(system, "SecurityHealthSystray.exe") }; break;
                case "explorer": usual = new[] { Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows), "explorer.exe") }; break;
                case "Docker Desktop": case "com.docker.backend": usual = new[] { Path.Combine(programs, @"Docker\Docker\Docker Desktop.exe") }; break;
                default: usual = new string[0]; break;
            }
            string at = usual.FirstOrDefault(File.Exists);
            if (at != null) return at;
            foreach (Process p in Process.GetProcessesByName(process))
                using (p) { if (at == null) try { at = p.MainModule.FileName; } catch (Exception) { } }
            return at;
        }
    }

    static class Places
    {
        static readonly string here = AppDomain.CurrentDomain.BaseDirectory;
        /// The folder with Squadron's own settings: next to the program, or the person's settings folder.
        public static string Settings
        {
            get
            {
                string chosen = Environment.GetEnvironmentVariable("SQUADRON_DIR");
                if (!string.IsNullOrEmpty(chosen)) return chosen;
                if (File.Exists(Path.Combine(here, "running.txt")) || File.Exists(Path.Combine(here, "groups.json"))) return here;
                return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Squadron");
            }
        }
        public static string Squadron
        {
            get
            {
                return new[] { Path.Combine(here, "Squadron.exe"), Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), @"Programs\Squadron\Squadron.exe") }.FirstOrDefault(File.Exists);
            }
        }
    }

    /// Colours, letters and the few shapes that every widget uses.
    static class Look
    {
        public static Color Accent, Ink = Hex("#f4f6f9"), Soft, Go = Hex("#a8cbe8"), Fin = Hex("#a9d9bd"), Warn = Hex("#ffc45c"), Bad = Hex("#ff4f57"), Glow, Ground;
        public static double Dip = 1.25;
        static readonly Dictionary<string, Brush> brushes = new Dictionary<string, Brush>();
        static readonly Dictionary<string, Pen> pens = new Dictionary<string, Pen>();
        static readonly Dictionary<string, Typeface> faces = new Dictionary<string, Typeface>();

        static Look() { Wear("graphite"); }

        public static Color Hex(string s) { return (Color)ColorConverter.ConvertFromString(s); }

        public static void Wear(string theme)
        {
            string[] c;
            switch (theme)
            {
                case "deep": c = new[] { "#6fd3f7", "#98a5b3", "#78d4f8", "#090c12" }; break;
                case "nebula": c = new[] { "#c2bbdc", "#a8a0b4", "#beb6dc", "#0c0a10" }; break;
                case "aurora": c = new[] { "#76e6d3", "#9aaba8", "#7ce8d6", "#080d0d" }; break;
                case "mars": c = new[] { "#f7bda4", "#b3a49e", "#fac0a8", "#0f0a09" }; break;
                case "steel": c = new[] { "#e2e8ef", "#a0a5ac", "#dee6f0", "#0b0b0d" }; break;
                default: c = new[] { "#eef1f5", "#9ba2ac", "#e2e9f3", "#0b0c0f" }; break;
            }
            Accent = Hex(c[0]); Soft = Hex(c[1]); Glow = Hex(c[2]); Ground = Hex(c[3]);
        }

        public static Brush Fill(Color c, double alpha = 1)
        {
            string key = c + "/" + alpha.ToString("0.00", CultureInfo.InvariantCulture);
            Brush b;
            if (brushes.TryGetValue(key, out b)) return b;
            if (brushes.Count > 400) brushes.Clear();
            b = new SolidColorBrush(Color.FromArgb((byte)(255 * alpha), c.R, c.G, c.B)); b.Freeze();
            return brushes[key] = b;
        }

        public static Pen Line(Color c, double width, double alpha = 1)
        {
            string key = c + "/" + alpha.ToString("0.00", CultureInfo.InvariantCulture) + "/" + width;
            Pen p;
            if (pens.TryGetValue(key, out p)) return p;
            if (pens.Count > 400) pens.Clear();
            p = new Pen(Fill(c, alpha), width); p.StartLineCap = p.EndLineCap = PenLineCap.Round; p.LineJoin = PenLineJoin.Round; p.Freeze();
            return pens[key] = p;
        }

        public static Color Of(Agent a)
        {
            switch (a.Kind) { case "you": return Warn; case "stuck": return Bad; case "done": return Fin; case "wait": case "idle": return Soft; default: return Go; }
        }

        public static FormattedText Words(string text, double size, Color c, bool strong = false, bool digits = false, double max = 0)
        {
            string key = (digits ? "Bahnschrift" : "Segoe UI") + strong;
            Typeface f;
            if (!faces.TryGetValue(key, out f)) faces[key] = f = new Typeface(new FontFamily(digits ? "Bahnschrift, Segoe UI" : "Segoe UI"), FontStyles.Normal, strong ? FontWeights.SemiBold : FontWeights.Normal, FontStretches.Normal);
            FormattedText t = new FormattedText(text, CultureInfo.CurrentCulture, FlowDirection.LeftToRight, f, size, Fill(c), Dip);
            t.MaxLineCount = 1; t.Trimming = TextTrimming.CharacterEllipsis;
            if (max > 0) t.MaxTextWidth = max;
            return t;
        }

        /// Writes one line. `align`: 0 starts at x, 1 is centred on x, 2 ends at x. Gives its width.
        public static double Say(DrawingContext dc, string text, double x, double y, double size, Color c, bool strong = false, bool digits = false, int align = 0, double max = 0)
        {
            FormattedText t = Words(text, size, c, strong, digits, max);
            double w = t.WidthIncludingTrailingWhitespace;
            dc.DrawText(t, new Point(align == 0 ? x : align == 1 ? x - w / 2 : x - w, y));
            return w;
        }

        public static Point On(double cx, double cy, double r, double degrees)
        {
            double a = (degrees - 90) * Math.PI / 180;
            return new Point(cx + r * Math.Cos(a), cy + r * Math.Sin(a));
        }

        /// Part of a circle, in degrees clockwise from the top.
        public static void Arc(DrawingContext dc, double cx, double cy, double r, double from, double sweep, Pen pen)
        {
            if (sweep <= 0) return;
            if (sweep >= 359.9) { dc.DrawEllipse(null, pen, new Point(cx, cy), r, r); return; }
            StreamGeometry g = new StreamGeometry();
            using (StreamGeometryContext c = g.Open()) { c.BeginFigure(On(cx, cy, r, from), false, false); c.ArcTo(On(cx, cy, r, from + sweep), new Size(r, r), 0, sweep > 180, SweepDirection.Clockwise, true, false); }
            g.Freeze();
            dc.DrawGeometry(null, pen, g);
        }

        public static void Bar(DrawingContext dc, double x, double y, double w, double percent, Color c)
        {
            dc.DrawRoundedRectangle(Fill(Glow, .13), null, new Rect(x, y, w, 5), 2.5, 2.5);
            if (percent > 0) dc.DrawRoundedRectangle(Fill(c), null, new Rect(x, y, Math.Max(5, w * Math.Min(100, percent) / 100), 5), 2.5, 2.5);
        }

        public static void Card(DrawingContext dc, double w, double h)
        {
            dc.DrawRoundedRectangle(Fill(Ground, .94), Line(Glow, 1, .14), new Rect(.5, .5, w - 1, h - 1), 14, 14);
        }

        public static string Until(double ms)
        {
            double m = Math.Max(1, Math.Round((ms - Clock.Ms) / 60000));
            return m < 60 ? m + " min" : m < 2880 ? Math.Floor(m / 60) + " h " + (m % 60) + " min" : Math.Round(m / 1440) + " days";
        }
    }

    static class Clock
    {
        static readonly Stopwatch run = Stopwatch.StartNew();
        /// Seconds since the start, for movement.
        public static double Now { get { return Fixed >= 0 ? Fixed : run.Elapsed.TotalSeconds; } }
        public static double Fixed = -1;
        public static double Ms { get { return (DateTime.UtcNow - new DateTime(1970, 1, 1, 0, 0, 0, DateTimeKind.Utc)).TotalMilliseconds; } }
    }
}
