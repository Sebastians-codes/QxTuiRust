using System.Buffers;
using QxTui.Animation;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Terminal;
using QxTui.Widgets;

namespace Oracle;

/// <summary>Whole frames of an app: a deep tree and a wide one of labels that read the app's
/// state. Each runs at 200x60 and 600x180, a full repaint and a
/// small change also at 1920x540. The wide tree's rows grow in height with the screen to cover
/// it. The same in
/// crates/parity/src/bench/widgets.rs.</summary>
internal static class BenchWidgets
{
    public static Dictionary<string, Func<Step>> Scenes()
    {
        var scenes = new Dictionary<string, Func<Step>>();
        foreach (var (name, deep) in new[] { ("deep", true), ("wide", false) })
        {
            foreach (var (width, height, suffix) in new[] { (200, 60, ""), (600, 180, "-600x180"), (1920, 540, "-1920x540") })
            {
                Step Run(Action<State, int> change) => Of(deep, width, height, change);
                bool largest = width == 1920;
                if (!largest || !deep)
                {
                    scenes[$"app-{name}-one{suffix}"] = () => Run((s, frame) => s.Texts[s.One] = Words[frame % Words.Length]);
                    scenes[$"app-{name}-all{suffix}"] = () => Run((s, frame) =>
                    {
                        for (int i = 0; i < s.Texts.Length; i++) s.Texts[i] = Words[(i + frame) % Words.Length];
                    });
                }
                if (largest) continue;
                int scale = height / 60;
                scenes[$"app-{name}-steady{suffix}"] = () => Run((_, _) => { });
                scenes[$"app-{name}-resize{suffix}"] = () => Run((s, frame) =>
                    s.Term.Resize(scale * (150 + frame * 7 % 80), scale * (40 + frame * 3 % 25)));
                scenes[$"app-{name}-churn{suffix}"] = () => Run(Churn);
                scenes[$"app-{name}-width{suffix}"] = () => Run((s, frame) =>
                {
                    s.Labels[s.One].Node.Width = 4 + frame % 9;
                    s.App.RequestLayout();
                });
            }
        }
        foreach (var (width, height, suffix) in new[] { (200, 60, ""), (600, 180, "-600x180") })
        {
            scenes[$"app-split-steady{suffix}"] = () => OfSplit(width, height, drag: false);
            scenes[$"app-split-drag{suffix}"] = () => OfSplit(width, height, drag: true);
        }
        foreach (var (width, height, suffix) in new[] { (200, 60, ""), (600, 180, "-600x180") })
        {
            foreach (string what in new[] { "steady", "title", "fold", "drag" })
                scenes[$"app-panels-{what}{suffix}"] = () => OfPanels(width, height, what);
            scenes[$"app-guide-steady{suffix}"] = () => OfGuide(width, height, change: false);
            scenes[$"app-guide-change{suffix}"] = () => OfGuide(width, height, change: true);
            scenes[$"app-spinners-still{suffix}"] = () => OfSpinners(width, height, millis: 0);
            scenes[$"app-spinners-turn{suffix}"] = () => OfSpinners(width, height, millis: 100);
        }
        return scenes;
    }

    /// <summary>Two panes of labels in rows, the line between them still or moving every
    /// frame.</summary>
    private static Step OfSplit(int width, int height, bool drag)
    {
        var s = new State { Root = Column(), Texts = new string[60] };
        for (int i = 0; i < s.Texts.Length; i++) s.Texts[i] = Words[i % Words.Length];
        var panes = new[] { Column(), Column() };
        for (int p = 0; p < 2; p++)
            for (int i = 0; i < 30; i++)
            {
                var label = Reads(s, p * 30 + i);
                label.Node.Height = 1;
                panes[p].AddChild(label);
            }
        var split = new Split(panes[0], panes[1]);
        split.Node.Grow = 1;
        s.Root.AddChild(split);
        s.Term.Resize(width, height);
        s.Term.ConsumeResize();
        s.App = new App(s.Term, s.Root.Node, targetFps: 60, time: s.Clock, asyncPresenting: false);
        Settle(s.App, s.Clock);
        return frame =>
        {
            s.Term.Written.ResetWrittenCount();
            if (drag) split.Ratio.Value = (20 + frame % 60) / 100f;
            s.App.RunFrame();
            return s.Term.Written.WrittenSpan;
        };
    }

    /// <summary>A boxed panel that folds, a divider and a panel under a header, each with 30
    /// labels.</summary>
    private static Step OfPanels(int width, int height, string what)
    {
        var s = new State { Root = Column(), Texts = new string[62] };
        for (int i = 0; i < s.Texts.Length; i++) s.Texts[i] = Words[i % Words.Length];
        var row = new Container();
        row.Node.Direction = FlexDirection.Row;
        row.Node.Grow = 1;
        var panels = new[]
        {
            new Panel(() => s.Texts[60]) { Collapsible = true },
            new Panel(() => s.Texts[61]) { Frame = PanelFrame.Header },
        };
        panels[1].Node.Grow = 1;
        for (int p = 0; p < 2; p++)
        {
            panels[p].Node.Direction = FlexDirection.Column;
            for (int i = 0; i < 30; i++)
            {
                var label = Reads(s, p * 30 + i);
                label.Node.Height = 1;
                panels[p].AddChild(label);
            }
        }
        var line = new Divider(panels[0], 40);
        row.AddChild(panels[0]);
        row.AddChild(line);
        row.AddChild(panels[1]);
        s.Root.AddChild(row);
        s.Term.Resize(width, height);
        s.Term.ConsumeResize();
        s.App = new App(s.Term, s.Root.Node, targetFps: 60, time: s.Clock, asyncPresenting: false);
        s.App.Theme = Theme.Night;
        Settle(s.App, s.Clock);
        return frame =>
        {
            s.Term.Written.ResetWrittenCount();
            if (what == "title") s.Texts[60] = s.Texts[61] = Words[frame % Words.Length];
            else if (what == "fold") panels[0].IsCollapsed = frame % 2 == 0;
            else if (what == "drag") line.Size.Set(20 + frame % 60);
            s.App.RunFrame();
            return s.Term.Written.WrittenSpan;
        };
    }

    /// <summary>Forty labels in a column, for an overlay to cover.</summary>
    private static State Covered(int width, int height)
    {
        var s = new State { Root = Column(), Texts = new string[40] };
        for (int i = 0; i < s.Texts.Length; i++) s.Texts[i] = Words[i % Words.Length];
        for (int i = 0; i < 40; i++)
        {
            var label = Reads(s, i);
            label.Node.Height = 1;
            s.Root.AddChild(label);
        }
        s.Term.Resize(width, height);
        s.Term.ConsumeResize();
        s.App = new App(s.Term, s.Root.Node, targetFps: 60, time: s.Clock, asyncPresenting: false);
        s.App.Theme = Theme.Night;
        return s;
    }

    private static Step Frames(State s, Action<int> change)
    {
        Settle(s.App, s.Clock);
        return frame =>
        {
            s.Term.Written.ResetWrittenCount();
            change(frame);
            s.App.RunFrame();
            return s.Term.Written.WrittenSpan;
        };
    }

    /// <summary>A key guide of 40 keys, still or listing others every frame.</summary>
    private static Step OfGuide(int width, int height, bool change)
    {
        var s = Covered(width, height);
        KeyGuide.Entry[] Entries(int from) =>
        [
            .. Enumerable.Range(0, 40).Select(i =>
                new KeyGuide.Entry(Words[i % 7][..1], Words[(i + from) % 7], i % 5 == 0)),
        ];
        KeyGuide.Entry[] first = Entries(0), second = Entries(1);
        var guide = new KeyGuide("Space", first);
        s.App.PushOverlay(guide);
        // the port swaps the two lists, starting with the second
        return Frames(s, frame =>
        {
            if (change) guide.Show("Space", frame % 2 == 0 ? second : first);
        });
    }

    /// <summary>Forty rows of a spinner and a label, the clock standing or giving each a step
    /// a frame.</summary>
    private static Step OfSpinners(int width, int height, int millis)
    {
        var s = new State { Root = Column(), Texts = new string[40] };
        for (int i = 0; i < s.Texts.Length; i++) s.Texts[i] = Words[i % Words.Length];
        for (int i = 0; i < 40; i++)
        {
            var row = new Container();
            row.Node.Direction = FlexDirection.Row;
            row.Node.Height = 1;
            row.AddChild(new Spinner());
            row.AddChild(Reads(s, i));
            s.Root.AddChild(row);
        }
        s.Term.Resize(width, height);
        s.Term.ConsumeResize();
        s.App = new App(s.Term, s.Root.Node, targetFps: 60, time: s.Clock, asyncPresenting: false);
        s.App.Theme = Theme.Night;
        return Frames(s, _ => s.Clock.Advance(TimeSpan.FromMilliseconds(millis)));
    }

    private static readonly string[] Words = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"];

    internal sealed class Sink : ITerminal
    {
        public readonly ArrayBufferWriter<byte> Written = new(1 << 20);
        public int Width { get; private set; } = 200;
        public int Height { get; private set; } = 60;
        private bool _resized;

        public void Resize(int width, int height)
        {
            (Width, Height) = (width, height);
            _resized = true;
        }

        public bool ConsumeResize()
        {
            bool resized = _resized;
            _resized = false;
            return resized;
        }

        /// <summary>Called when the app's buffer is finished, right before it is drawn.</summary>
        public Action? Finished;

        // the one question an app asks between the two
        public bool Settling
        {
            get
            {
                Finished?.Invoke();
                return false;
            }
        }

        public readonly Queue<byte> Input = new();
        public bool TryReadInput(out byte b) => Input.TryDequeue(out b);
        public void Write(ReadOnlySpan<byte> bytes) => Written.Write(bytes);
        public void Enter() { }
        public void Exit() { }
        public void Dispose() { }
    }

    internal sealed class State
    {
        public readonly Sink Term = new();
        public readonly VirtualTimeSource Clock = new();
        public string[] Texts = [];
        public readonly List<Label> Labels = [];
        public int One;
        public Container Root = null!;
        public Container? Extra;
        public App App = null!;
    }

    private static Container Column()
    {
        var c = new Container();
        c.Node.Direction = FlexDirection.Column;
        return c;
    }

    private static Container Row()
    {
        var c = new Container();
        c.Node.Direction = FlexDirection.Row;
        return c;
    }

    private static Label Reads(State s, int i)
    {
        var label = new Label(() => s.Texts[i]);
        s.Labels.Add(label);
        return label;
    }

    internal static State Build(bool deep, int width, int height)
    {
        var s = new State { Root = Column() };
        var tree = Column();
        tree.Node.Grow = 1;
        s.Root.AddChild(tree);
        if (deep)
        {
            s.Texts = new string[60];
            var at = tree;
            for (int d = 0; d < 60; d++)
            {
                var label = Reads(s, d);
                label.Node.Width = 8;
                label.Node.Height = 1;
                at.AddChild(label);
                var next = d % 2 == 0 ? Row() : Column();
                next.Node.Grow = 1;
                next.Node.PadX = d % 2;
                at.AddChild(next);
                at = next;
            }
            s.One = 5;
        }
        else
        {
            s.Texts = new string[1000];
            for (int r = 0; r < 50; r++)
            {
                var row = Row();
                row.Node.Height = height / 50;
                tree.AddChild(row);
                for (int c = 0; c < 20; c++)
                {
                    var label = Reads(s, r * 20 + c);
                    label.Node.Grow = 1;
                    row.AddChild(label);
                }
            }
            s.One = 137;
        }
        for (int i = 0; i < s.Texts.Length; i++) s.Texts[i] = Words[i % Words.Length];
        s.Term.Resize(width, height);
        s.Term.ConsumeResize();
        s.App = new App(s.Term, s.Root.Node, targetFps: 60, time: s.Clock, asyncPresenting: false);
        return s;
    }

    /// <summary>A panel of 1,040 widgets comes on even frames and goes on odd ones.</summary>
    private static void Churn(State s, int frame)
    {
        if (s.Extra is { } old)
        {
            s.Root.RemoveChild(old);
            s.Extra = null;
            return;
        }
        var panel = Column();
        panel.Node.Grow = 1;
        for (int r = 0; r < 40; r++)
        {
            var row = Row();
            row.Node.Height = 1;
            panel.AddChild(row);
            for (int c = 0; c < 25; c++)
            {
                var label = Reads(s, (r + c) % s.Texts.Length);
                label.Node.Grow = 1;
                row.AddChild(label);
            }
        }
        s.Root.AddChild(panel);
        s.Extra = panel;
    }

    /// <summary>The first frame, and the repaint it owes a moment after the first size, which
    /// would else fall among the timed frames of a slow scene.</summary>
    internal static void Settle(App app, VirtualTimeSource clock)
    {
        app.RunFrame();
        clock.Advance(TimeSpan.FromSeconds(1));
        app.RunFrame();
    }

    private static Step Of(bool deep, int width, int height, Action<State, int> change)
    {
        var s = Build(deep, width, height);
        Settle(s.App, s.Clock);
        return frame =>
        {
            s.Term.Written.ResetWrittenCount();
            change(s, frame);
            s.App.RunFrame();
            return s.Term.Written.WrittenSpan;
        };
    }
}
