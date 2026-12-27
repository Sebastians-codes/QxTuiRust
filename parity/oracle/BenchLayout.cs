using System.Buffers;
using QxTui.Layout;

namespace Oracle;

/// <summary>Layout: a deep tree and a wide one, a resize and an animated change. The same in
/// crates/parity/src/bench/layout.rs.</summary>
internal static class BenchLayout
{
    public static Dictionary<string, Func<Step>> Scenes() => new()
    {
        ["layout-deep"] = () => Of(Deep(), (t, _) => t.Compute(200, 60)),
        ["layout-wide"] = () => Of(Wide(), (t, _) => t.Compute(200, 60)),
        ["layout-resize"] = () => Of(Wide(), (t, frame) => t.Compute(120 + frame * 7 % 130, 40 + frame * 3 % 50)),
        ["layout-animate"] = () => Of(Wide(), Animate),
    };

    private sealed class Tree
    {
        public readonly LayoutNode Root = new();
        public readonly List<LayoutNode> Nodes = [];
        private readonly List<LayoutNode> _changed = new(4096);

        public Tree() => Nodes.Add(Root);

        public LayoutNode Child(LayoutNode parent, LayoutNode child)
        {
            parent.Add(child);
            Nodes.Add(child);
            return child;
        }

        public void Compute(int width, int height)
        {
            LayoutNode.Compute(Root, width, height);
            _changed.Clear();
            Root.CollectChanged(_changed);
        }

        public int Changed => _changed.Count;
    }

    private static Step Of(Tree t, Action<Tree, int> step)
    {
        var written = new ArrayBufferWriter<byte>(1 << 20);
        Bench.Shown = _ =>
        {
            written.ResetWrittenCount();
            Out.Int(written, t.Changed);
            foreach (var n in t.Nodes)
            {
                Out.Int(written, n.Rect.X);
                Out.Int(written, n.Rect.Y);
                Out.Int(written, n.Rect.W);
                Out.Int(written, n.Rect.H);
            }
            return written.WrittenSpan;
        };
        return frame =>
        {
            step(t, frame);
            return default;
        };
    }

    private static Tree Deep()
    {
        var t = new Tree();
        var at = t.Root;
        for (int d = 0; d < 60; d++)
        {
            t.Child(at, new LayoutNode { Width = 2, Height = 1 });
            var direction = d % 2 == 0 ? FlexDirection.Row : FlexDirection.Column;
            at = t.Child(at, new LayoutNode { Direction = direction, Grow = 1, PadX = d % 2 });
        }
        return t;
    }

    private static Tree Wide()
    {
        var t = new Tree();
        for (int r = 0; r < 100; r++)
        {
            var row = t.Child(t.Root, new LayoutNode
            {
                Direction = FlexDirection.Row,
                Gap = 1,
                Height = r % 3 == 0 ? 1 : null,
                Grow = r % 3 != 0 ? 1 : 0,
            });
            for (int c = 0; c < 10; c++)
                t.Child(row, (c % 5) switch
                {
                    0 => new LayoutNode { Width = 10, Height = 1 },
                    1 => new LayoutNode { Grow = 1 },
                    2 => new LayoutNode { WidthPercent = 12.5f },
                    3 => new LayoutNode { Basis = 5, Grow = 2 },
                    _ => new LayoutNode { Grow = 1, MinWidth = 4, MaxWidth = 9 },
                });
        }
        return t;
    }

    private static void Animate(Tree t, int frame)
    {
        t.Nodes[1 + 11 * 40].Reveal = frame % 20 / 20.0f;
        t.Nodes[1 + 11 * 60 + 1].Width = 10 + frame % 30;
        t.Compute(200, 60);
    }
}
