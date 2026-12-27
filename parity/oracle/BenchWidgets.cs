using System.Buffers;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Terminal;
using QxTui.Widgets;

namespace Oracle;

/// <summary>Whole frames of an app: a deep tree and a wide one of labels that read the app's
/// state. The same in crates/parity/src/bench/widgets.rs.</summary>
internal static class BenchWidgets
{
    public static Dictionary<string, Func<Step>> Scenes()
    {
        var scenes = new Dictionary<string, Func<Step>>();
        foreach (var (name, deep) in new[] { ("deep", true), ("wide", false) })
        {
            scenes[$"app-{name}-steady"] = () => Of(deep, (_, _) => { });
            scenes[$"app-{name}-one"] = () => Of(deep, (s, frame) => s.Texts[s.One] = Words[frame % Words.Length]);
            scenes[$"app-{name}-all"] = () => Of(deep, (s, frame) =>
            {
                for (int i = 0; i < s.Texts.Length; i++) s.Texts[i] = Words[(i + frame) % Words.Length];
            });
            scenes[$"app-{name}-resize"] = () => Of(deep, (s, frame) => s.Term.Resize(150 + frame * 7 % 80, 40 + frame * 3 % 25));
            scenes[$"app-{name}-churn"] = () => Of(deep, Churn);
        }
        return scenes;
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

        public bool TryReadInput(out byte b) { b = 0; return false; }
        public void Write(ReadOnlySpan<byte> bytes) => Written.Write(bytes);
        public void Enter() { }
        public void Exit() { }
        public void Dispose() { }
    }

    private sealed class State
    {
        public readonly Sink Term = new();
        public string[] Texts = [];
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

    private static Label Reads(State s, int i) => new(() => s.Texts[i]);

    private static State Build(bool deep)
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
                row.Node.Height = 1;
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
        s.App = new App(s.Term, s.Root.Node, targetFps: 60, asyncPresenting: false);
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

    private static Step Of(bool deep, Action<State, int> change)
    {
        var s = Build(deep);
        s.App.RunFrame();
        return frame =>
        {
            s.Term.Written.ResetWrittenCount();
            change(s, frame);
            s.App.RunFrame();
            return s.Term.Written.WrittenSpan;
        };
    }
}
