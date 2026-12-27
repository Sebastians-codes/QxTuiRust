using System.Text;
using QxTui.Core;
using QxTui.Render;
using Rect = QxTui.Layout.Rect;

namespace Oracle;

/// <summary>The small painters on one buffer. Every line answers what the call answered and then
/// the buffer. Where the C# is wrong (parity/DIVERGENCES.md) the call is put right here.</summary>
internal static class Painters
{
    private static readonly BoxStyle[] Styles = [BoxStyles.Single, BoxStyles.Double, BoxStyles.Rounded, BoxStyles.Heavy];

    public static void Run(Script s, Reply r)
    {
        CellBuffer b = null!;
        var history = new RingHistory(1);
        HalfBlockSurface surface = null!;
        foreach (var l in s.Lines)
        {
            string answer = "";
            switch (l.Verb)
            {
                case "new":
                    b = new CellBuffer(l.Int(), l.Int());
                    surface = new HalfBlockSurface(b, 0, 0, 0, 0, Cell.Empty);
                    break;
                case "set_clip": b.SetClip(new Rect(l.Int(), l.Int(), l.Int(), l.Int())); break;
                case "reset_clip": b.ResetClip(); break;
                case "clear_dirty": b.ClearDirty(); break;
                case "text": b.WriteText(l.Int(), l.Int(), l.Text(), l.Int(), l.Int()); break;
                case "box":
                    Box.Draw(b, l.Int(), l.Int(), l.Int(), l.Int(), Styles[l.Int()], l.Int(),
                        l.Bool() ? l.Text() : null, l.Int(), l.Bool());
                    break;
                case "steps":
                    answer = string.Join('\n', KeyHints.Steps(Joined(l.Text())).Select(keys => string.Join('\t', keys)));
                    break;
                case "name": answer = KeyHints.Name(l.Text()); break;
                case "hint_text": answer = KeyHints.Text(Joined(l.Text())); break;
                case "hint":
                    var clip = Clip(l);
                    int x = l.Int(), y = l.Int();
                    string hint = l.Text();
                    var style = (KeyHintStyle)l.Int();
                    // as written it is never taken apart, so never wrong
                    if (style == KeyHintStyle.Caps) hint = Joined(hint);
                    int width = KeyHints.Width(hint, style);
                    int drawn = KeyHints.Draw(b, clip, x, y, hint, style, l.Int(), l.Int(), l.Int());
                    answer = $"{width} {drawn}";
                    break;
                case "cap_color":
                    var theme = Theme.Night with { Text = l.Int() };
                    answer = $"{KeyHints.CapColor(theme, l.Int(), l.Bool())}";
                    break;
                case "status": answer = Status(b, l); break;
                case "surface":
                    surface = new HalfBlockSurface(b, l.Int(), l.Int(), Math.Max(0, l.Int()), Math.Max(0, l.Int()),
                        new Cell { Char = ' ', Fg = l.Int(), Bg = l.Int() });
                    answer = $"{surface.CellWidth} {surface.CellHeight}";
                    break;
                case "pixel": surface.SetPixel(l.Int(), l.Int(), l.Int()); break;
                case "unlight": surface.Clear(); break;
                case "draw":
                    // a lit cell off screen throws: put its pixels out first, it shows nowhere
                    for (int py = 0; py < surface.PixelHeight; py++)
                        for (int px = 0; px < surface.PixelWidth; px++)
                            if (!b.InBounds(surface.OriginX + px, surface.OriginY + py / 2))
                                surface.SetPixel(px, py, -1);
                    surface.Draw();
                    break;
                case "ring": history = new RingHistory(Math.Max(1, l.Int())); break;
                case "push": history.Push(l.Float()); break;
                case "forget": history.Clear(); break;
                case "sample":
                    float at = l.Float(), floor = l.Float();
                    answer = $"{history.Count} {history.Pushed.Value} {Bits(history.AtInterp(at))} {Bits(history.Max(floor))}";
                    for (int i = 0; i < history.Count; i++) answer += $" {Bits(history[i])}";
                    break;
                case "spark":
                    SparklinePainter.Draw(b, Clip(l), l.Int(), l.Int(), l.Int(), history, l.Int(), l.Float(), l.Float(), l.Float());
                    break;
                case "bar":
                    var within = Clip(l);
                    int bx = l.Int(), by = l.Int(), bw = Math.Max(0, l.Int());
                    BarPainter.Draw(b, within, bx, by, bw, l.Float(), l.Int(), l.Text()[0], l.Text()[0], l.Int());
                    break;
                default: throw new ArgumentException(l.Verb);
            }
            r.Add($"{answer}\n{Buffers.Dump(b)}");
        }
    }

    private static RenderClip Clip(Line l) => new(l.Int(), l.Int(), l.Int(), l.Int());

    // the sign and payload of a NaN are the processor's business
    private static string Bits(float v) => float.IsNaN(v) ? "nan" : BitConverter.SingleToInt32Bits(v).ToString();

    /// <summary>The hint without the '+' that ends a step and joins nothing: the C# throws on it.</summary>
    private static string Joined(string hint)
    {
        var steps = hint.Split(' ');
        for (int n = 0; n < steps.Length; n++)
        {
            string step = steps[n];
            int start = 0;
            for (int i = 0; i < step.Length; i++)
                if (step[i] == '+' && i != start) start = i + 1;
            if (step.Length > 0 && start == step.Length) steps[n] = step[..^1];
        }
        return string.Join(' ', steps);
    }

    private static string Status(CellBuffer b, Line l)
    {
        var clip = Clip(l);
        int x = l.Int(), y = l.Int(), width = l.Int(), fg = l.Int(), bg = l.Int(), gap = l.Int();
        var sides = new StatusItem[2][];
        for (int side = 0; side < 2; side++)
        {
            sides[side] = new StatusItem[l.Int()];
            for (int i = 0; i < sides[side].Length; i++)
                sides[side][i] = new StatusItem(l.Text(), l.Int(), l.Int(), l.Bool(), l.Int(), l.Bool()) { MinWidth = l.Int() };
        }
        var shown = new StringBuilder();
        var (left, right) = StatusLine.Fit(sides[0], sides[1], width, gap);
        foreach (var (_, text) in left) shown.Append(text).Append('|');
        shown.Append('\n');
        foreach (var (_, text) in right) shown.Append(text).Append('|');

        // the C# fills past the line's end when it starts left of the clip, and fills its row
        // inside the clip or not: end the clip with the line, or let nothing be painted
        bool outside = width > 0 && (y < clip.Y || y >= clip.Bottom);
        var within = width > 0 && x < clip.X
            ? new RenderClip(clip.X, clip.Y, Math.Max(0, Math.Min(clip.W, x + width - clip.X)), clip.H)
            : clip;
        var old = outside ? b.SetClip(new Rect(0, 0, 0, 0)) : default;
        int free = StatusLine.Paint(b, within, x, y, width, sides[0], sides[1], bg, fg, gap);
        if (outside) b.SetClip(old);
        return $"{free}\n{shown}";
    }
}
