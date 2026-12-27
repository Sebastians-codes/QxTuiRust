using QxTui.Animation;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Widgets;

namespace Oracle;

/// <summary>The frame loop with something coming in: 200 timers of different intervals, and
/// fifty messages a frame as a busy job sends them, each changing one of 1,000 labels. The same
/// in crates/parity/src/bench/loops.rs.</summary>
internal static class BenchLoop
{
    private static readonly string[] Words = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"];
    private const int Labels = 1000;
    private static readonly TimeSpan Frame = TimeSpan.FromMilliseconds(16);

    private sealed record Show(int At, int Word);

    public static Dictionary<string, Func<Step>> Scenes()
    {
        var scenes = new Dictionary<string, Func<Step>>();
        foreach (var (name, timers, posted) in new[] { ("timers", 200, 0), ("messages", 0, 50) })
        {
            foreach (var (width, height, suffix) in new[] { (200, 60, ""), (600, 180, "-600x180"), (1920, 540, "-1920x540") })
            {
                if (width == 1920 && timers > 0) continue;
                scenes[$"app-loop-{name}{suffix}"] = () => Of(width, height, timers, posted);
            }
        }
        return scenes;
    }

    private static Container Flex(FlexDirection direction)
    {
        var c = new Container();
        c.Node.Direction = direction;
        return c;
    }

    private static Step Of(int width, int height, int timers, int posted)
    {
        var words = new int[Labels];
        for (int i = 0; i < Labels; i++) words[i] = i % Words.Length;
        var root = Flex(FlexDirection.Column);
        for (int r = 0; r < 50; r++)
        {
            var row = Flex(FlexDirection.Row);
            row.Node.Height = height / 50;
            root.AddChild(row);
            for (int c = 0; c < 20; c++)
            {
                int at = r * 20 + c;
                var label = new Label(() => Words[words[at]]);
                label.Node.Grow = 1;
                row.AddChild(label);
            }
        }
        var term = new BenchWidgets.Sink();
        term.Resize(width, height);
        term.ConsumeResize();
        var clock = new VirtualTimeSource();
        var app = new App(term, root.Node, targetFps: 60, time: clock, asyncPresenting: false);
        app.OnMessage<Show>(m => words[m.At] = m.Word);
        for (int i = 0; i < timers; i++)
        {
            int at = i * 5;
            app.Scheduler.Every(Frame * (1 + i * 7 % 30), _ => words[at] = (words[at] + 1) % Words.Length);
        }
        // past the repaint that follows a first frame
        app.RunFrame();
        clock.Advance(TimeSpan.FromMilliseconds(200));
        app.RunFrame();
        return frame =>
        {
            term.Written.ResetWrittenCount();
            for (int k = 0; k < posted; k++)
                app.Post(new Show((frame * 7 + k * 37) % Labels, (frame + k) % Words.Length));
            clock.Advance(Frame);
            app.RunFrame();
            return term.Written.WrittenSpan;
        };
    }
}
