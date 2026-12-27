using System.Runtime.CompilerServices;
using System.Text;
using QxTui.Core;
using QxTui.Animation;
using QxTui.Layout;
using QxTui.Widgets;

namespace Oracle;

/// <summary>Whole frames of a text field typed into and of a long tree. The same in
/// crates/parity/src/bench/typed.rs.</summary>
internal static class BenchTyped
{
    private static readonly string[] Words = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"];

    [UnsafeAccessor(UnsafeAccessorKind.Method, Name = "set_Pointer")]
    private static extern void SetPointer(App app, Point at);

    public static Dictionary<string, Func<Step>> Scenes()
    {
        var scenes = new Dictionary<string, Func<Step>>();
        // the largest size only for a small change and a full repaint
        foreach (var (w, h, all) in new[] { (200, 60, true), (600, 180, true), (1920, 540, false) })
        {
            scenes[$"field-key-{w}x{h}"] = () => Field(w, h, multiline: false);
            scenes[$"tree-scroll-{w}x{h}"] = () => Tree(w, h, (tree, _, _) => tree.ScrollBy(3));
            if (!all) continue;
            scenes[$"field-lines-{w}x{h}"] = () => Field(w, h, multiline: true);
            // the first folder closes on even frames and opens on odd ones
            scenes[$"tree-toggle-{w}x{h}"] = () => Tree(w, h, (tree, first, frame) =>
            {
                first.Expanded = frame % 2 == 1;
                tree.Invalidate();
            });
        }
        return scenes;
    }

    private static Step Frames(int width, int height, Widget widget, Action<int> change)
    {
        var term = new BenchWidgets.Sink();
        term.Resize(width, height);
        var clock = new VirtualTimeSource();
        var app = new App(term, widget.Node, targetFps: 60, time: clock, asyncPresenting: false);
        // no mouse has moved, so it is nowhere (parity/DIVERGENCES.md)
        SetPointer(app, new Point(-1, -1));
        app.RunFrame();
        // the repaint it owes a moment after the first size would else fall among the timed
        // frames of a slow scene
        clock.Advance(TimeSpan.FromSeconds(1));
        app.RunFrame();
        return frame =>
        {
            term.Written.ResetWrittenCount();
            change(frame);
            app.RunFrame();
            return term.Written.WrittenSpan;
        };
    }

    /// <summary>Words from the <paramref name="from"/>th on, as many as fit in
    /// <paramref name="columns"/>.</summary>
    private static string Line(int from, int columns)
    {
        var line = new StringBuilder();
        for (int i = from; ; i++)
        {
            string word = Words[i % Words.Length];
            if (line.Length + word.Length + 1 > columns) return line.ToString();
            line.Append(word).Append(' ');
        }
    }

    /// <summary>A key goes into the field, which starts over every 32 frames so as not to
    /// grow.</summary>
    // TODO a key through the focused field, once the port's Ui has focus
    private static Step Field(int width, int height, bool multiline)
    {
        string initial = multiline
            ? string.Join('\n', Enumerable.Range(0, height / 2).Select(i => Line(i, width * 3 / 4)))
            : Line(0, width / 2);
        var field = new TextField { Multiline = multiline };
        field.SetText(initial);
        return Frames(width, height, field, frame =>
        {
            if (frame % 32 == 0) field.SetText(initial);
            field.InsertText(frame % 5 == 4 ? " " : "a");
        });
    }

    /// <summary>A thousand open folders of 99 files each: 100,000 rows.</summary>
    private static Step Tree(int width, int height, Action<TreeView, TreeNode, int> change)
    {
        var root = new TreeNode("root");
        TreeNode? first = null;
        for (int f = 0; f < 1000; f++)
        {
            var folder = new TreeNode($"folder {f}");
            for (int i = 1; i < 100; i++) folder.Add($"file {f}.{i}");
            root.Add(folder);
            first ??= folder;
        }
        var tree = new TreeView(root) { ShowRoot = false };
        return Frames(width, height, tree, frame => change(tree, first!, frame));
    }
}
