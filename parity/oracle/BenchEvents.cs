using System.Buffers;
using QxTui.Animation;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Render;
using QxTui.Terminal;
using QxTui.Widgets;

namespace Oracle;

/// <summary>Input to an app with a big tree: a pointer crossing 1,000 widgets and a key to one
/// sixty levels down, at 200x60 and at three times
/// that. The same in crates/parity/src/bench/events.rs.</summary>
internal static class BenchEvents
{
    public static Dictionary<string, Func<Step>> Scenes()
    {
        var scenes = new Dictionary<string, Func<Step>>();
        foreach (var (scale, size) in new[] { (1, ""), (3, "-600x180") })
        {
            scenes[$"app-mouse-move{size}"] = () => Of(scale, () => Wide(scale), (sink, frame) =>
                sink.Send($"\x1b[<35;{frame * 37 % (200 * scale) + 1};{frame * 7 % (50 * scale) + 1}M"));
            scenes[$"app-key-deep{size}"] = () => Of(scale, Deep, (sink, _) => sink.Send("a"));
        }
        return scenes;
    }

    /// <summary>Shows whether the pointer is over it and how many keys it took.</summary>
    private sealed class Probe : Widget
    {
        private int _keys;

        public override void Render(CellBuffer buffer)
        {
            var r = Rect;
            buffer.FillRect(r.X, r.Y, r.W, r.H, new Cell { Char = ' ', Fg = -1, Bg = -1 });
            string text = Hovered ? "#" : ".";
            buffer.WriteTextClipped(Clip, r.X, r.Y, text, fg: -1, bg: -1);
            buffer.WriteTextClipped(Clip, r.X + 2, r.Y, Digits[_keys % 10], fg: -1, bg: -1);
        }

        public override bool HandleKey(KeyEvent ev)
        {
            _keys++;
            Invalidate();
            return true;
        }

        private static readonly string[] Digits = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    }

    private static Container Flex(FlexDirection direction)
    {
        var c = new Container();
        c.Node.Direction = direction;
        return c;
    }

    private static (Container, Widget?) Wide(int scale)
    {
        var root = Flex(FlexDirection.Column);
        for (int r = 0; r < 50; r++)
        {
            var row = Flex(FlexDirection.Row);
            row.Node.Height = scale;
            root.AddChild(row);
            for (int c = 0; c < 20; c++)
            {
                var probe = new Probe();
                probe.Node.Grow = 1;
                row.AddChild(probe);
            }
        }
        return (root, null);
    }

    private static (Container, Widget?) Deep()
    {
        var root = Flex(FlexDirection.Column);
        var at = root;
        for (int d = 0; d < 60; d++)
        {
            var next = Flex(d % 2 == 0 ? FlexDirection.Row : FlexDirection.Column);
            next.Node.Grow = 1;
            at.AddChild(next);
            at = next;
        }
        var probe = new Probe { Focusable = true };
        probe.Node.Grow = 1;
        at.AddChild(probe);
        return (root, probe);
    }

    private static Step Of(int scale, Func<(Container, Widget?)> build, Action<Sink, int> input)
    {
        var sink = new Sink(200 * scale, 60 * scale);
        var (root, focused) = build();
        var clock = new VirtualTimeSource();
        var app = new App(sink, root.Node, targetFps: 60, time: clock, asyncPresenting: false);
        if (focused is not null) app.Focus(focused);
        BenchWidgets.Settle(app, clock);
        return frame =>
        {
            sink.Written.ResetWrittenCount();
            input(sink, frame);
            app.RunFrame();
            return sink.Written.WrittenSpan;
        };
    }

    private sealed class Sink(int width, int height) : ITerminal
    {
        public readonly ArrayBufferWriter<byte> Written = new(1 << 20);
        private readonly Queue<byte> _input = new(64);
        public int Width { get; } = width;
        public int Height { get; } = height;

        public void Send(string text)
        {
            foreach (char c in text) _input.Enqueue((byte)c);
        }

        public bool ConsumeResize() => false;
        public bool TryReadInput(out byte b) => _input.TryDequeue(out b);
        public void Write(ReadOnlySpan<byte> bytes) => Written.Write(bytes);
        public void Enter() { }
        public void Exit() { }
        public void Dispose() { }
    }
}
