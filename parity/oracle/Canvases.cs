using QxTui.Core;
using QxTui.Layout;
using QxTui.Render;

namespace Oracle;

/// <summary>What a widget paints through its Canvas. Every line answers with the buffer.</summary>
internal static class Canvases
{
    private static readonly BoxStyle[] Styles = [BoxStyles.Single, BoxStyles.Double, BoxStyles.Rounded, BoxStyles.Heavy];

    public static void Run(Script s, Reply r)
    {
        var b = new CellBuffer(1, 1);
        Rect rect = default;
        RenderClip clip = default;
        var theme = Theme.Night;
        foreach (var l in s.Lines)
        {
            string answer = "";
            var c = new Canvas(b, rect, clip, theme);
            switch (l.Verb)
            {
                case "new": b = new CellBuffer(l.Int(), l.Int()); break;
                case "clip": b.SetClip(new Rect(l.Int(), l.Int(), l.Int(), l.Int())); break;
                case "unclip": b.ResetClip(); break;
                case "clear_dirty": b.ClearDirty(); break;
                case "canvas":
                    rect = new Rect(l.Int(), l.Int(), l.Int(), l.Int());
                    clip = new RenderClip(l.Int(), l.Int(), l.Int(), l.Int());
                    break;
                case "fill": c.Fill(l.Int()); break;
                case "fill_rect": c.Fill(l.Int(), l.Int(), l.Int(), l.Int(), l.Int()); break;
                case "text": answer = $"{c.Text(l.Int(), l.Int(), l.Text(), l.Int(), l.Int(), l.Bool())}"; break;
                case "fit": answer = $"{c.TextFit(l.Int(), l.Int(), l.Int(), l.Text(), l.Int(), l.Int(), l.Bool())}"; break;
                case "right":
                    int y = l.Int();
                    answer = $"{c.TextRight(y, l.Text(), l.Int(), l.Int(), l.Bool(), l.Int())}";
                    break;
                case "centered": answer = $"{c.TextCentered(l.Int(), l.Text(), l.Int(), l.Int(), l.Bool())}"; break;
                case "wrapped":
                    answer = $"{c.Wrapped(l.Int(), l.Int(), l.Int(), l.Text(), l.Int(), l.Int(), l.Bool(), l.Int())}";
                    break;
                case "box":
                    int bx = l.Int(), by = l.Int(), bw = l.Int(), bh = l.Int();
                    var style = Styles[l.Int()];
                    int? border = l.Bool() ? l.Int() : null;
                    string? title = l.Bool() ? l.Text() : null;
                    int? titleFg = l.Bool() ? l.Int() : null;
                    c.Box(bx, by, bw, bh, style, border, title, titleFg);
                    break;
                case "hline": c.HLine(l.Int(), l.Int(), l.Int(), l.Int(), l.Text()[0]); break;
                case "vline": c.VLine(l.Int(), l.Int(), l.Int(), l.Int(), l.Text()[0]); break;
                case "style": c.Style(l.Int(), l.Int(), l.Int(), (CellStyle)l.Int()); break;
                case "role": answer = $"{c.Color((ThemeRole)l.Int())}"; break;
                default: throw new ArgumentException(l.Verb);
            }
            r.Add($"{answer}\n{Buffers.Dump(b)}");
        }
    }
}
