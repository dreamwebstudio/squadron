// What each widget shows. Every one draws itself from the last answer, so a picture never waits for anything.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Input;
using System.Windows.Media;

namespace SquadronWidgets
{
    abstract class Widget : FrameworkElement
    {
        public Feed Feed;
        public abstract string Title { get; }
        /// The name in the settings file.
        public abstract string Key { get; }
        /// Redrawn all the time while it can be seen, and not only when something changed.
        public virtual bool Moves { get { return false; } }
        /// Redrawn every second.
        public virtual bool Ticks { get { return false; } }
        protected State S { get { return Feed.Now; } }
        protected Point? Mouse;

        protected Widget() { UseLayoutRounding = true; SnapsToDevicePixels = true; }

        public virtual void Learn() { }

        protected abstract void Draw(DrawingContext dc);

        protected override void OnRender(DrawingContext dc) { Draw(dc); }
        protected override HitTestResult HitTestCore(PointHitTestParameters p) { return new PointHitTestResult(this, p.HitPoint); }
        protected override void OnMouseMove(MouseEventArgs e) { Mouse = e.GetPosition(this); base.OnMouseMove(e); if (!Moves) InvalidateVisual(); }
        protected override void OnMouseLeave(MouseEventArgs e) { Mouse = null; base.OnMouseLeave(e); InvalidateVisual(); }

        protected bool Waiting(DrawingContext dc, double x, double y)
        {
            if (S.Live) return false;
            Look.Say(dc, Places.Squadron == null ? "Squadron is not on this PC" : "Waiting for Squadron", x, y, 13, Look.Soft, align: 1);
            return true;
        }
    }

    /// The sessions at work, circling their number, each with its helpers around it.
    class AgentsWidget : Widget
    {
        public override string Title { get { return "Agents"; } }
        public override string Key { get { return "agents"; } }
        public override bool Moves { get { return true; } }
        const double X = 170, Y = 160, Far = 116;

        public AgentsWidget() { Width = 340; Height = 366; }

        protected override void Draw(DrawingContext dc)
        {
            Look.Card(dc, Width, Height);
            double t = Clock.Now;
            dc.DrawEllipse(null, Look.Line(Look.Glow, 1, .1), new Point(X, Y), Far, Far);
            dc.DrawEllipse(null, Look.Line(Look.Glow, 1, .06), new Point(X, Y), Far + 27, Far + 27);
            if (Waiting(dc, X, Y - 9)) return;

            List<Agent> open = S.Agents.Where(a => a.Open && a.Kind != "idle").OrderBy(a => a.Order).ToList();
            List<Agent> leads = S.Agents.Where(a => a.Open && a.Lead).OrderBy(a => a.Order).ThenByDescending(a => a.Last).Take(9).OrderBy(a => a.Id, StringComparer.Ordinal).ToList();
            int work = S.Agents.Count(a => a.Working), you = S.Agents.Count(a => a.Kind == "you"), stuck = S.Agents.Count(a => a.Kind == "stuck");

            // One piece of the ring for each agent
            double turn = t * 5 % 360;
            if (open.Count == 0) dc.DrawEllipse(null, Look.Line(Look.Glow, 4, .14), new Point(X, Y), 62, 62);
            else
            {
                double each = 360.0 / open.Count, gap = open.Count == 1 ? 0 : Math.Min(9, each * .38);
                for (int i = 0; i < open.Count; i++) Look.Arc(dc, X, Y, 62, turn + i * each, Math.Max(1, each - gap), Look.Line(Look.Of(open[i]), 4));
            }
            for (int i = 0; i < 60; i++) { Point a = Look.On(X, Y, 71, i * 6), b = Look.On(X, Y, i % 5 == 0 ? 76 : 73.5, i * 6); dc.DrawLine(Look.Line(Look.Glow, 1, i % 5 == 0 ? .3 : .15), a, b); }

            bool note = you + stuck > 0;
            Look.Say(dc, work.ToString(), X, Y - (note ? 41 : 36), 48, Look.Ink, true, true, 1);
            Look.Say(dc, "at work", X, Y + (note ? 9 : 16), 12.5, Look.Soft, align: 1);
            if (note) Look.Say(dc, you > 0 ? you + (you == 1 ? " needs you" : " need you") : stuck + (stuck == 1 ? " is stuck" : " are stuck"), X, Y + 26, 12.5, you > 0 ? Look.Warn : Look.Bad, true, align: 1);

            // Which one the words below are about: the one under the mouse, or each in turn
            Agent told = null;
            for (int i = 0; i < leads.Count; i++)
            {
                Point at = Place(i, leads.Count, t);
                if (Mouse.HasValue && (Mouse.Value - at).Length < 22) told = leads[i];
            }
            if (told == null && leads.Count > 0) { List<Agent> now = leads.Where(a => a.Kind == "you").ToList(); if (now.Count == 0) now = leads.Where(a => a.Working).ToList(); if (now.Count == 0) now = leads; told = now[(int)(t / 5) % now.Count]; }

            for (int i = 0; i < leads.Count; i++)
            {
                Agent a = leads[i]; Color c = Look.Of(a); Point p = Place(i, leads.Count, t);
                Vector way = p - new Point(X, Y); way.Normalize();
                Point from = new Point(X, Y) + way * 78, to = p - way * 18;
                dc.DrawLine(Look.Line(c, 1, a == told ? .8 : .28), from, to);
                if (a.Working) { double f = (t * .45 + i * .37) % 1; dc.DrawEllipse(Look.Fill(c), null, from + (to - from) * f, 1.8, 1.8); }
                dc.DrawEllipse(Look.Fill(Look.Ground), Look.Line(Look.Glow, 2.5, .2), p, 15, 15);
                if (a.Percent > 0) Look.Arc(dc, p.X, p.Y, 15, 0, 3.6 * a.Percent, Look.Line(c, 2.5));
                if (a.Kind == "you" || a.Kind == "stuck") Look.Say(dc, "!", p.X, p.Y - 10, 16, c, true, true, 1);
                else if (a.Working && a.Kind != "wait") for (int k = 0; k < 3; k++) dc.DrawEllipse(Look.Fill(c, .3 + .7 * Math.Pow(Math.Sin(t * 2.4 - k * .7), 2)), null, new Point(p.X - 5 + k * 5, p.Y), 1.7, 1.7);
                else for (int k = -1; k < 2; k += 2) dc.DrawLine(Look.Line(c, 2, .8), new Point(p.X + k * 2.6, p.Y - 3.5), new Point(p.X + k * 2.6, p.Y + 3.5));
                if (a == told) dc.DrawEllipse(null, Look.Line(c, 1, .55), p, 20, 20);
                List<Agent> help = S.Agents.Where(h => !h.Lead && h.Open && h.Session == a.Session).Take(12).ToList();
                for (int k = 0; k < help.Count; k++) dc.DrawEllipse(Look.Fill(Look.Of(help[k])), null, Look.On(p.X, p.Y, 24, t * 16 + k * 360.0 / help.Count), 2, 2);
            }

            dc.DrawLine(Look.Line(Look.Glow, 1, .1), new Point(18, 312), new Point(322, 312));
            if (told == null) { Look.Say(dc, "No agents right now", X, 329, 13, Look.Soft, align: 1); return; }
            double end = 322;
            if (told.Percent >= 0) end -= Look.Say(dc, told.Percent + "%", 322, 322, 17, Look.Ink, true, true, 2) + 12;
            Look.Say(dc, told.Name, 18, 319, 13.5, Look.Ink, true, max: end - 18);
            Look.Say(dc, told.Doing, 18, 338, 12.5, Look.Of(told), max: end - 18);
        }

        static Point Place(int i, int n, double t) { return Look.On(X, Y, Far, t * 1.6 + 30 + i * 360.0 / n); }
    }

    /// One tool: how much of its plan is used, and what its sessions are doing.
    class ToolWidget : Widget
    {
        readonly string tool, title;
        readonly int rows, limits;
        public override string Title { get { return title; } }
        public override string Key { get { return tool.ToLowerInvariant(); } }
        public override bool Ticks { get { return true; } }

        public ToolWidget(string tool, string title, int limits, int rows) { this.tool = tool; this.title = title; this.limits = limits; this.rows = rows; Width = 340; Height = 62 + limits * 43 + 12 + rows * 41 + 8; }

        protected override void Draw(DrawingContext dc)
        {
            Look.Card(dc, Width, Height);
            dc.PushTransform(new MatrixTransform(1, 0, 0, 1, 18, 18));
            dc.DrawGeometry(tool == "Claude" ? Look.Fill(Look.Hex("#D97757")) : Look.Fill(Look.Ink), null, tool == "Claude" ? Logos.Claude : Logos.ChatGPT);
            dc.Pop();
            List<Agent> all = S.Agents.Where(a => a.Tool == tool && a.Open).ToList(), leads = all.Where(a => a.Lead).OrderBy(a => a.Order).ThenByDescending(a => a.Last).ToList();
            int work = all.Count(a => a.Working);
            int you = all.Count(a => a.Kind == "you");
            double used = S.Live ? Look.Say(dc, you > 0 ? you + (you == 1 ? " needs you" : " need you") : work == 0 ? "Quiet" : work + " at work", 322, 21, 12.5, you > 0 ? Look.Warn : work == 0 ? Look.Soft : Look.Go, align: 2) : 0;
            Look.Say(dc, title, 52, 18, 16, Look.Ink, true, max: 258 - used);
            if (Waiting(dc, 170, Height / 2)) return;

            double y = 58;
            List<Usage> plan = S.Usages.Where(u => u.Tool == tool).OrderBy(u => u.Window == "weekly" ? 1 : 0).Take(limits).ToList();
            foreach (Usage u in plan)
            {
                bool over = S.Past("usage", u.Used);
                Look.Say(dc, u.Window.Substring(0, 1).ToUpperInvariant() + u.Window.Substring(1), 18, y, 13, Look.Ink);
                double w = Look.Say(dc, Math.Round(u.Used) + "%", 322, y - 1, 15, over ? Look.Bad : Look.Ink, true, true, 2);
                Look.Say(dc, "resets in " + Look.Until(u.Resets), 322 - w - 10, y + 1, 12, Look.Soft, align: 2);
                Look.Bar(dc, 18, y + 23, 304, u.Used, over ? Look.Bad : Look.Accent);
                y += 43;
            }
            if (plan.Count == 0) Look.Say(dc, "No limit saved yet", 18, y + 4, 13, Look.Soft);
            y = 62 + limits * 43;
            dc.DrawLine(Look.Line(Look.Glow, 1, .1), new Point(18, y), new Point(322, y));
            y += 12;
            if (leads.Count == 0) { Look.Say(dc, "Nothing open right now", 170, y + rows * 41 / 2.0 - 16, 13, Look.Soft, align: 1); return; }
            foreach (Agent a in leads.Take(rows))
            {
                Color c = Look.Of(a);
                dc.DrawEllipse(null, Look.Line(Look.Glow, 2.5, .18), new Point(30, y + 16), 10.5, 10.5);
                if (a.Percent > 0) Look.Arc(dc, 30, y + 16, 10.5, 0, 3.6 * a.Percent, Look.Line(c, 2.5));
                dc.DrawEllipse(Look.Fill(c), null, new Point(30, y + 16), 3.2, 3.2);
                double end = 322;
                if (a.Percent >= 0) end -= Look.Say(dc, a.Percent + "%", 322, y + 7, 14, Look.Ink, true, true, 2) + 10;
                Look.Say(dc, a.Name, 52, y - 1, 13, Look.Ink, true, max: end - 52);
                Look.Say(dc, a.Doing, 52, y + 16, 12, c, max: end - 52);
                y += 41;
            }
        }
    }

    /// Processor, memory and graphics card, and how much more fits.
    class ComputerWidget : Widget
    {
        public override string Title { get { return "This PC"; } }
        public override string Key { get { return "pc"; } }
        public ComputerWidget() { Width = 340; Height = 212; }

        protected override void Draw(DrawingContext dc)
        {
            Look.Card(dc, Width, Height);
            if (Waiting(dc, 170, 96)) return;
            double memory = 100 * S.MemoryUsed / S.MemoryTotal;
            Dial(dc, S.Card >= 0 ? 62 : 100, S.Cpu, "CPU", S.Threads + " threads", S.Past("cpu", S.Cpu));
            Dial(dc, S.Card >= 0 ? 170 : 240, memory, "Memory", Math.Round(S.MemoryUsed / 1073741824) + " of " + Math.Round(S.MemoryTotal / 1073741824) + " GB", S.Past("memory", memory));
            if (S.Card >= 0) Dial(dc, 278, S.Card, "Graphics", S.CardTemp >= 0 ? Math.Round(S.CardTemp) + "°C" : "", S.Past("card", S.CardTemp));

            // The processor over the last minutes
            List<double> past = Feed.CpuPast;
            if (past.Count > 1)
            {
                StreamGeometry g = new StreamGeometry();
                using (StreamGeometryContext c = g.Open())
                    for (int i = 0; i < past.Count; i++)
                    {
                        Point p = new Point(322 - (past.Count - 1 - i) * 304.0 / 59, 172 - 22 * Math.Min(100, past[i]) / 100);
                        if (i == 0) c.BeginFigure(p, false, false); else c.LineTo(p, true, true);
                    }
                g.Freeze();
                dc.DrawGeometry(null, Look.Line(Look.Go, 1.6), g);
            }
            dc.DrawLine(Look.Line(Look.Glow, 1, .1), new Point(18, 176), new Point(322, 176));
            string more = S.Room < 0 ? "Measuring how many agents fit" : S.Room < 1 ? "No room for more agents" : S.Room >= 30 ? "Room for 30 or more agents" : "Room for about " + S.Room + " more agent" + (S.Room == 1 ? "" : "s");
            Look.Say(dc, more, 18, 184, 12.5, S.Room >= 0 && S.Room < 1 ? Look.Warn : Look.Ink, true);
            if (S.Room >= 0 && S.Room < 30) Look.Say(dc, S.RoomEnds == "memory" ? "memory first" : "processor first", 322, 185, 12, Look.Soft, align: 2);
        }

        static void Dial(DrawingContext dc, double x, double n, string name, string note, bool over)
        {
            const double y = 60, r = 38;
            Color c = over ? Look.Bad : Look.Accent;
            Look.Arc(dc, x, y, r, 225, 270, Look.Line(Look.Glow, 5, .14));
            if (n >= 1) Look.Arc(dc, x, y, r, 225, 2.7 * Math.Min(100, n), Look.Line(c, 5));
            for (int i = 0; i <= 10; i++) dc.DrawLine(Look.Line(Look.Glow, 1, .3), Look.On(x, y, r - 7, 225 + i * 27), Look.On(x, y, r - 9.5, 225 + i * 27));
            Look.Say(dc, Math.Round(n) + "%", x, y - 13, 20, over ? Look.Bad : Look.Ink, true, true, 1);
            Look.Say(dc, name, x, 98, 13, Look.Ink, true, align: 1);
            Look.Say(dc, note, x, 115, 12, Look.Soft, align: 1);
        }
    }

    /// How many tokens went by, and what they would have cost on the API.
    class TokensWidget : Widget
    {
        public override string Title { get { return "Tokens"; } }
        public override string Key { get { return "tokens"; } }
        public TokensWidget() { Width = 340; Height = 254; }
        public override void Learn() { if (S.Live) Height = Saves ? 280 : 254; }
        bool Saves { get { return S.Paid > 0 && S.Tokens != null && S.Tokens.Ready && Cost(2) > S.Paid; } }
        double Cost(int span) { return S.Tokens.Spans[span].Sum(x => x.Cost); }

        static string Many(double n)
        {
            System.Globalization.CultureInfo c = System.Globalization.CultureInfo.InvariantCulture;
            return n < 1e3 ? n.ToString("0", c) : n < 1e6 ? (n / 1e3).ToString(n < 1e4 ? "0.0" : "0", c) + "K" : n < 1e9 ? (n / 1e6).ToString(n < 1e7 ? "0.0" : "0", c) + "M" : (n / 1e9).ToString(n < 1e10 ? "0.00" : "0.0", c) + "B";
        }
        static string Money(double n) { return "$" + n.ToString(n < 100 ? "0.00" : "#,0", System.Globalization.CultureInfo.InvariantCulture); }

        protected override void Draw(DrawingContext dc)
        {
            Look.Card(dc, Width, Height);
            if (Waiting(dc, 170, Height / 2 - 9)) return;
            Tokens t = S.Tokens;
            if (t == null) { Look.Say(dc, "Counting your tokens", 170, Height / 2 - 9, 13, Look.Soft, align: 1); return; }
            Look.Say(dc, "Tokens today", 18, 14, 13.5, Look.Ink, true);
            Look.Say(dc, t.Ready ? "API cost, estimated" : "Still counting, " + t.Percent + "%", 322, 15, 12, t.Ready ? Look.Soft : Look.Warn, align: 2);
            Look.Say(dc, Many(t.Spans[0].Sum(x => x.Tokens)), 17, 31, 38, Look.Ink, true, true);
            Look.Say(dc, Money(Cost(0)), 322, 40, 26, Look.Ink, true, true, 2);

            // Which tool they went to
            double at = 18;
            foreach (Spent x in t.Spans[0].Take(2))
            {
                dc.PushTransform(new MatrixTransform(.68, 0, 0, .68, at, 86));
                dc.DrawGeometry(x.Tool == "Claude" ? Look.Fill(Look.Hex("#D97757")) : Look.Fill(Look.Ink), null, x.Tool == "Claude" ? Logos.Claude : Logos.ChatGPT);
                dc.Pop();
                at += 23; at += Look.Say(dc, x.Tool, at, 85, 12.5, Look.Soft) + 6; at += Look.Say(dc, Many(x.Tokens), at, 87, 12.5, Look.Ink, true, true) + 18;
            }
            if (t.Spans[0].Count == 0) Look.Say(dc, "Nothing yet today", 18, 85, 12.5, Look.Soft);

            // One bar for each of the last 30 days
            double most = Math.Max(.01, t.Days.Count == 0 ? 0 : t.Days.Max());
            for (int i = 0; i < t.Days.Count; i++)
            {
                double h = t.Days[i] <= 0 ? 2 : Math.Max(3, 48 * t.Days[i] / most), x = 18 + i * 10.24;
                dc.DrawRoundedRectangle(i == t.Days.Count - 1 ? Look.Fill(Look.Accent) : Look.Fill(Look.Glow, t.Days[i] <= 0 ? .14 : .42), null, new Rect(x, 166 - h, 7, h), 1.5, 1.5);
            }
            dc.DrawLine(Look.Line(Look.Glow, 1, .1), new Point(18, 180), new Point(322, 180));
            for (int i = 1; i < 3; i++) Row(dc, 188 + (i - 1) * 26, i == 1 ? "7 days" : "30 days", Many(t.Spans[i].Sum(x => x.Tokens)), Money(Cost(i)), Look.Ink);
            if (Saves) Row(dc, 240, "Saved with your plans", "", Money(Cost(2) - S.Paid), Look.Fin);
        }

        static void Row(DrawingContext dc, double y, string name, string tokens, string cost, Color c)
        {
            Look.Say(dc, name, 18, y + 2, 13, c == Look.Ink ? Look.Soft : c);
            if (tokens != "") Look.Say(dc, tokens, 214, y + 3, 15, Look.Ink, true, true, 2);
            Look.Say(dc, cost, 322, y + 3, 15, c, true, true, 2);
        }
    }

    class ClockWidget : Widget
    {
        public override string Title { get { return "Clock"; } }
        public override string Key { get { return "clock"; } }
        public override bool Ticks { get { return true; } }
        public ClockWidget() { Width = 340; Height = 122; }

        protected override void Draw(DrawingContext dc)
        {
            Look.Card(dc, Width, Height);
            DateTime now = DateTime.Now;
            string format = System.Globalization.CultureInfo.CurrentCulture.DateTimeFormat.ShortTimePattern;
            bool half = format.Contains("t");
            double w = Look.Say(dc, now.ToString(half ? "h:mm" : "H:mm"), 17, 11, 60, Look.Ink, true, true);
            if (half) Look.Say(dc, now.ToString("tt"), 17 + w + 8, 49, 17, Look.Soft, true, true);
            Look.Say(dc, now.ToString("dddd, MMMM d"), 18, 85, 14, Look.Soft);
            // One mark for each second
            for (int i = 0; i < 60; i++) dc.DrawLine(i <= now.Second ? Look.Line(Look.Accent, 2) : Look.Line(Look.Glow, 2, .16), Look.On(278, 61, 33, i * 6), Look.On(278, 61, 39, i * 6));
            Look.Say(dc, now.Second.ToString("00"), 278, 48, 21, Look.Ink, true, true, 1);
        }
    }

    class DrivesWidget : Widget
    {
        public override string Title { get { return "Drives"; } }
        public override string Key { get { return "drives"; } }
        public DrivesWidget() { Width = 340; Height = 164; }
        public override void Learn() { if (S.Live) Height = 20 + Math.Max(1, Math.Min(8, S.Drives.Count)) * 48; }

        protected override void Draw(DrawingContext dc)
        {
            Look.Card(dc, Width, Height);
            if (Waiting(dc, 170, Height / 2 - 9)) return;
            double y = 16;
            foreach (Drive d in S.Drives.Take(8))
            {
                double used = 100 * (1 - d.Free / d.Total);
                bool over = S.Past("drive", used);
                Look.Say(dc, d.Letter, 18, y + 3, 24, over ? Look.Bad : Look.Ink, true, true, max: 40);
                double free = d.Free / 1073741824, w = Look.Say(dc, (free >= 1000 ? (free / 1024).ToString("0.0") + " TB" : Math.Round(free) + " GB") + " free", 322, y, 12.5, over ? Look.Bad : Look.Ink, true, align: 2);
                Look.Say(dc, d.Label == "" ? "Drive " + d.Letter : d.Label, 54, y, 12.5, Look.Soft, max: 258 - w);
                Look.Bar(dc, 54, y + 23, 268, used, over ? Look.Bad : Look.Accent);
                y += 48;
            }
        }
    }

    /// The apps and Docker containers that ask the most of the computer.
    class RunningWidget : Widget
    {
        public override string Title { get { return "What's running"; } }
        public override string Key { get { return "running"; } }
        const int Rows = 4;
        public RunningWidget() { Width = 340; Height = 412; }
        public override void Learn() { if (S.Live) Height = S.Docker == "missing" ? 210 : 412; }

        protected override void Draw(DrawingContext dc)
        {
            Look.Card(dc, Width, Height);
            if (Waiting(dc, 170, Height / 2 - 9)) return;
            Head(dc, 15, "Using your PC the most");
            Cards(dc, 42, S.Apps);
            if (S.Docker == "missing") return;
            string docker = S.Docker == "on" ? S.Boxes.Count == 0 ? "" : " (" + S.Boxes.Count + " running)" : "";
            Head(dc, 217, "Docker" + docker);
            if (S.Docker == "checking") Look.Say(dc, "Looking for containers", 18, 247, 13, Look.Soft);
            else if (S.Docker != "on") Look.Say(dc, "Docker is closed", 18, 247, 13, Look.Soft);
            else if (S.Boxes.Count == 0) Look.Say(dc, "No containers running", 18, 247, 13, Look.Soft);
            else Cards(dc, 244, S.Boxes);
        }

        static void Head(DrawingContext dc, double y, string words)
        {
            Look.Say(dc, words, 18, y - 1, 13.5, Look.Ink, true, max: 190);
            Look.Say(dc, "CPU", 246, y + 1, 11.5, Look.Soft, align: 2);
            Look.Say(dc, "Memory", 322, y + 1, 11.5, Look.Soft, align: 2);
        }

        /// One flat card for each, with the program's own icon.
        static void Cards(DrawingContext dc, double y, List<Load> list)
        {
            foreach (Load x in list.Take(Rows))
            {
                dc.DrawRoundedRectangle(Look.Fill(Look.Glow, .07), null, new Rect(10, y, 320, 36), 9, 9);
                if (x.Icon != null) dc.DrawImage(x.Icon, new Rect(18, y + 8, 20, 20));
                else { dc.DrawRoundedRectangle(Look.Fill(Look.Glow, .16), null, new Rect(18, y + 8, 20, 20), 5, 5); Look.Say(dc, x.Name.Substring(0, Math.Min(1, x.Name.Length)).ToUpperInvariant(), 28, y + 10, 11.5, Look.Ink, true, align: 1); }
                Look.Say(dc, x.Name, 47, y + 9, 13, Look.Ink, max: 152);
                if (x.Cpu >= 0) Look.Say(dc, (x.Cpu >= .05 && x.Cpu < 10 ? x.Cpu.ToString("0.0") : Math.Round(x.Cpu).ToString()) + "%", 246, y + 10, 14, x.Cpu >= 25 ? Look.Warn : x.Cpu >= 1 ? Look.Ink : Look.Soft, true, true, 2);
                if (x.Memory >= 0) { double gb = x.Memory / 1073741824; Look.Say(dc, gb >= 1 ? gb.ToString("0.0") + " GB" : Math.Round(gb * 1024) + " MB", 322, y + 10, 14, gb >= 1 ? Look.Ink : Look.Soft, true, true, 2); }
                y += 40;
            }
        }
    }
}
