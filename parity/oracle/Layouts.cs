using System.Globalization;
using System.Text;
using QxTui.Layout;

namespace Oracle;

/// <summary>Layout: trees built and changed node by node, computed, and read back.</summary>
public static class Layouts
{
    public static void Run(Script script, Reply reply)
    {
        var nodes = new List<LayoutNode>();
        foreach (var l in script.Lines)
        {
            switch (l.Verb)
            {
                case "node":
                {
                    int parent = l.Int();
                    var node = new LayoutNode { Tag = nodes.Count };
                    Set(node, l);
                    if (parent >= 0) nodes[parent].Add(node);
                    nodes.Add(node);
                    break;
                }
                case "set": Set(nodes[l.Int()], l); break;
                case "detach":
                case "drop":
                {
                    var node = nodes[l.Int()];
                    node.Parent?.Remove(node);
                    break;
                }
                case "append":
                {
                    int parent = l.Int();
                    var child = nodes[l.Int()];
                    // the port's append moves: the C# Add would leave it in both lists
                    child.Parent?.Remove(child);
                    nodes[parent].Add(child);
                    break;
                }
                case "compute": LayoutNode.Compute(nodes[l.Int()], l.Int(), l.Int()); break;
                case "place": nodes[l.Int()].Place(new Rect(l.Int(), l.Int(), l.Int(), l.Int())); break;
                case "rects":
                {
                    var s = new StringBuilder();
                    while (l.More)
                    {
                        var n = nodes[l.Int()];
                        s.Append($"{n.Tag}: {Show(n.Rect)} was {Show(n.PreviousRect)} {(n.RectChanged ? 1 : 0)}; ");
                    }
                    reply.Add(s.ToString());
                    break;
                }
                case "changed":
                {
                    var changed = new List<LayoutNode>();
                    nodes[l.Int()].CollectChanged(changed);
                    reply.Add(string.Join(' ', changed.Select(n => n.Tag)));
                    break;
                }
                case "natural":
                {
                    var n = nodes[l.Int()];
                    int room = l.Int();
                    reply.Add($"{n.NaturalWidth(room)} {n.NaturalHeight(room)}");
                    break;
                }
                case "sib":
                {
                    var n = nodes[l.Int()];
                    var p = n.Parent;
                    // a detached node keeps naming its old parent here; the port's has none
                    reply.Add(p is null || !p.Children.Contains(n)
                        ? "- - 0"
                        : $"{p.NextSiblingOf(n)?.Tag ?? "-"} {p.PrevSiblingOf(n)?.Tag ?? "-"} {(p.HasGrowSiblingOf(n) ? 1 : 0)}");
                    break;
                }
                case "near":
                {
                    var anchor = new Point(l.Int(), l.Int());
                    var size = new Size(l.Int(), l.Int());
                    var screen = new Rect(l.Int(), l.Int(), l.Int(), l.Int());
                    reply.Add(Show(Placement.Near(anchor, size, screen, l.Int(), l.Bool())));
                    break;
                }
                default: throw new InvalidOperationException(l.Verb);
            }
        }
    }

    private static string Show(Rect r) => $"{r.X},{r.Y},{r.W},{r.H}";

    private static void Set(LayoutNode n, Line l)
    {
        while (l.More)
        {
            var word = l.Text();
            int eq = word.IndexOf('=');
            string key = word[..eq], v = word[(eq + 1)..];
            int? i = v == "-" ? null : int.TryParse(v, out var x) ? x : null;
            float? f = v == "-" ? null : float.TryParse(v, CultureInfo.InvariantCulture, out var y) ? y : null;
            switch (key)
            {
                case "dir": n.Direction = (FlexDirection)i!.Value; break;
                case "align": n.Align = (AlignItems)i!.Value; break;
                case "just": n.Justify = (JustifyContent)i!.Value; break;
                case "gap": n.Gap = i!.Value; break;
                case "inset": n.ChildInset = i!.Value; break;
                case "padx": n.PadX = i!.Value; break;
                case "pady": n.PadY = i!.Value; break;
                case "col": n.Collapsed = i!.Value != 0; break;
                case "w": n.Width = i; break;
                case "h": n.Height = i; break;
                case "wp": n.WidthPercent = f; break;
                case "hp": n.HeightPercent = f; break;
                case "grow": n.Grow = f!.Value; break;
                case "shrink": n.Shrink = f!.Value; break;
                case "basis": n.Basis = f; break;
                case "reveal": n.Reveal = f!.Value; break;
                case "minw": n.MinWidth = i; break;
                case "maxw": n.MaxWidth = i; break;
                case "minh": n.MinHeight = i; break;
                case "maxh": n.MaxHeight = i; break;
                case "meas": n.Measure = Content(v); break;
                case "nat": n.Natural = Content(v); break;
                default: throw new InvalidOperationException(key);
            }
        }
    }

    /// <summary>Content sizes as data, "kind,a,b", the same as the test's.</summary>
    private static Func<Size, Size>? Content(string spec)
    {
        if (spec == "-") return null;
        var p = spec.Split(',').Select(int.Parse).ToArray();
        int kind = p[0], a = p[1], b = p[2];
        return kind switch
        {
            0 => _ => new Size(a, b),
            // a text of a cells, wrapping
            1 => s => new Size(Math.Min(a, Math.Max(0, s.Width)),
                a <= 0 ? 0 : (a - 1) / Math.Max(1, s.Width) + 1),
            _ => s => new Size(s.Width - a, s.Height - b),
        };
    }
}
