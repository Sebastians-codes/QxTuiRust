using QxTui.Core;
using QxTui.Layout;
using QxTui.Widgets;

namespace Oracle;

/// <summary>Frames with a menu bar and a tab strip under the wide tree of
/// <see cref="BenchWidgets"/>. The same in crates/parity/src/bench/bars.rs.</summary>
internal static class BenchBars
{
    public static Dictionary<string, Func<Step>> Scenes()
    {
        var scenes = new Dictionary<string, Func<Step>>();
        foreach (var (width, height, suffix) in new[] { (200, 60, ""), (600, 180, "-600x180"), (1920, 540, "-1920x540") })
        {
            void Add(string what, Func<BenchWidgets.State, MenuBar, TabStrip, QxTui.Reactive.Signal<int>, Action<int>> change) =>
                scenes[$"bars-{what}{suffix}"] = () => Of(width, height, change);

            Add("still", (_, bar, strip, _) => _ =>
            {
                bar.Invalidate();
                strip.Invalidate();
            });
            Add("tabs", (_, _, _, selected) => frame => selected.Set(frame % 30));
            Add("hover", (s, _, _, _) => frame =>
            {
                foreach (char c in $"\x1b[<35;{frame % 40 + 1};{height - 1}M") s.Term.Input.Enqueue((byte)c);
            });
            Add("menu", (_, bar, _, _) => frame => bar.Open(frame % 6));
        }
        return scenes;
    }

    private static Menu Titled(string title) =>
        new(title, [.. Enumerable.Range(0, 8).Select(i => new MenuItem($"item {i}", Msg: i, Hint: "ctrl+x"))]);

    private static Step Of(int width, int height, Func<BenchWidgets.State, MenuBar, TabStrip, QxTui.Reactive.Signal<int>, Action<int>> make)
    {
        var s = BenchWidgets.Build(false, width, height);
        var bar = new MenuBar([Titled("File"), Titled("Edit"), Titled("View"), Titled("Go"), Titled("Run"), Titled("Help")])
        {
            Search = () => "workspace",
            Leading = [new BarButton("←", () => { }), new BarButton("→", () => { })],
            Trailing = [new BarButton("◧", () => { }), new BarButton("⬓", () => { })],
        };
        s.Root.AddChild(bar);
        var titles = Enumerable.Range(0, 30).Select(i => $"file{i}.rs").ToList();
        var selected = new QxTui.Reactive.Signal<int>(0);
        var strip = new TabStrip(selected, () => titles) { Closed = _ => { }, Added = () => { } };
        s.Root.AddChild(strip);
        // the selected tab's blanks are underlined. Only the strip's row is looked through, to
        // keep what that adds to the C#'s time small
        Bench.StandIns = true;
        s.Term.Finished = () => LinedBlanks.Mark(s.App.Back.Raw.Slice(strip.Rect.Y * width, width));
        var change = make(s, bar, strip, selected);
        s.App.RunFrame();
        return frame =>
        {
            s.Term.Written.ResetWrittenCount();
            change(frame);
            s.App.RunFrame();
            return s.Term.Written.WrittenSpan;
        };
    }
}
