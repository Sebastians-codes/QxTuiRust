using QxTui.Animation;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Terminal;
using QxTui.Widgets;

namespace Oracle;

/// <summary>Whole frames of a small app: a filter field over a tree, a page of text beside them
/// and a modal with a field of its own. The same in crates/parity/src/bench/notes.rs.</summary>
internal static class BenchNotes
{
    [System.Runtime.CompilerServices.UnsafeAccessor(System.Runtime.CompilerServices.UnsafeAccessorKind.Method, Name = "set_Pointer")]
    private static extern void SetPointer(App app, Point at);

    private sealed class Screen
    {
        public TextField Filter = null!;
        public TreeView Tree = null!;
        public TextField? Name;
    }

    public static Dictionary<string, Func<Step>> Scenes()
    {
        var scenes = new Dictionary<string, Func<Step>>();
        foreach (var (w, h) in new[] { (200, 60), (600, 180) })
        {
            var size = $"{w}x{h}";
            scenes[$"notes-steady-{size}"] = () => Of(w, h, ModalBackdrop.None, (_, _) => { });
            scenes[$"notes-paint-{size}"] = () => Of(w, h, ModalBackdrop.None, (s, _) =>
            {
                s.Filter.Invalidate();
                s.Tree.Invalidate();
                s.Name!.Invalidate();
            });
            scenes[$"notes-move-{size}"] = () => Of(w, h, null, (s, frame) =>
                s.Tree.HandleKey(KeyEvent.Of(frame % 64 < 32 ? Key.Down : Key.Up)));
            scenes[$"notes-type-{size}"] = () => Of(w, h, null, (s, frame) => Type(s.Filter, frame), typing: true);
            // the screen behind a dimming modal is blank
            scenes[$"notes-modal-{size}"] = () => Of(w, h, ModalBackdrop.Dim, (s, frame) => Type(s.Name!, frame));
        }
        return scenes;
    }

    private static void Type(TextField field, int frame)
    {
        if (frame % 32 == 0) field.SetText("");
        field.HandleKey(KeyEvent.OfChar(frame % 5 == 4 ? ' ' : 'a'));
    }

    private static Container Box(FlexDirection direction)
    {
        var c = new Container();
        c.Node.Direction = direction;
        return c;
    }

    private static Label Text(string text) => new(() => text);

    /// <summary>The keyboard is the modal's where <paramref name="backdrop"/> opens one, else
    /// the filter's when <paramref name="typing"/> and the tree's when not.</summary>
    private static Step Of(int width, int height, ModalBackdrop? backdrop, Action<Screen, int> change,
        bool typing = false)
    {
        var root = Box(FlexDirection.Column);
        root.AddChild(Text("Notes"));
        var body = Box(FlexDirection.Row);
        body.Node.Grow = 1;
        root.AddChild(body);
        var left = Box(FlexDirection.Column);
        left.Node.Width = 24;
        body.AddChild(left);
        var s = new Screen { Filter = new TextField { Placeholder = "filter", MenuAt = null } };
        left.AddChild(s.Filter);
        var notes = new TreeNode("root");
        for (int f = 0; f < 40; f++)
        {
            var folder = new TreeNode($"folder {f}");
            for (int i = 0; i < 10; i++) folder.Add($"note {f}.{i}");
            notes.Add(folder);
        }
        s.Tree = new TreeView(notes) { ShowRoot = false, DragExpandDelay = TimeSpan.Zero };
        s.Tree.Node.Grow = 1;
        left.AddChild(s.Tree);
        var page = Box(FlexDirection.Column);
        page.Node.Grow = 1;
        page.Node.PadX = 1;
        body.AddChild(page);
        for (int i = 0; i < 20; i++) page.AddChild(Text($"line {i} of the note on the page, long enough to be read"));
        root.AddChild(Text("ready"));

        var term = new BenchWidgets.Sink();
        term.Resize(width, height);
        var clock = new VirtualTimeSource();
        var app = new App(term, root.Node, targetFps: 60, time: clock, asyncPresenting: false);
        // no mouse has moved, so it is nowhere (parity/DIVERGENCES.md)
        SetPointer(app, new Point(-1, -1));
        if (backdrop is { } behind)
        {
            var modal = new Modal("New note", () => [], dim: behind != ModalBackdrop.None,
                chips: [new ChipAction("ok"), new ChipAction("cancel")], backdrop: behind)
            {
                BodyRows = 1,
            };
            s.Name = new TextField { Placeholder = "name", MenuAt = null };
            modal.Body = s.Name;
            app.PushOverlay(modal);
            app.Focus(s.Name);
        }
        else app.Focus(typing ? s.Filter : s.Tree);
        BenchWidgets.Settle(app, clock);
        return frame =>
        {
            term.Written.ResetWrittenCount();
            change(s, frame);
            app.RunFrame();
            return term.Written.WrittenSpan;
        };
    }
}
