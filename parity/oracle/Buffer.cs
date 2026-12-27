using System.Text;
using QxTui.Render;
using Rect = QxTui.Layout.Rect;

namespace Oracle;

/// <summary>Buffers by number; every line but "new" answers what the call answered and then the
/// whole buffer it was about.</summary>
internal static class Buffers
{
    public static void Run(Script s, Reply r)
    {
        var buffers = new CellBuffer[2];
        foreach (var l in s.Lines)
        {
            int n = l.Int();
            string answer = "";
            if (l.Verb == "new") buffers[n] = new CellBuffer(l.Int(), l.Int());
            var b = buffers[n];
            switch (l.Verb)
            {
                case "new": break;
                case "set_clip":
                    var old = b.SetClip(new Rect(l.Int(), l.Int(), l.Int(), l.Int()));
                    answer = $"{old.X} {old.Y} {old.W} {old.H}";
                    break;
                case "reset_clip": b.ResetClip(); break;
                case "put":
                    int x = l.Int(), y = l.Int();
                    var cell = Cell(l);
                    // outside: the clip drops the write (a scratch cell), the buffer throws
                    try { b[x, y] = cell; }
                    catch (IndexOutOfRangeException) { }
                    break;
                case "fill": b.FillRect(l.Int(), l.Int(), l.Int(), l.Int(), Cell(l)); break;
                case "blit": b.BlitFrom(buffers[l.Int()], l.Int(), l.Int(), l.Int(), l.Int()); break;
                case "move": b.MoveRows(new Rect(l.Int(), l.Int(), l.Int(), l.Int()), l.Int()); break;
                case "text":
                    var clip = new RenderClip(l.Int(), l.Int(), l.Int(), l.Int());
                    answer = $"{b.WriteTextClipped(clip, l.Int(), l.Int(), l.Text(), l.Int(), l.Int(), l.Bool())}";
                    break;
                case "plain":
                    answer = $"{b.WriteText(l.Int(), l.Int(), l.Text(), l.Int(), l.Int(), l.Bool())}";
                    break;
                case "resize": b.Resize(l.Int(), l.Int(), l.Bool()); break;
                case "clear": b.Clear(); break;
                case "clear_dirty": b.ClearDirty(); break;
                case "mark_row": b.MarkRow(l.Int()); break;
                case "mark_all": b.MarkAllDirty(); break;
                default: throw new ArgumentException(l.Verb);
            }
            r.Add($"{answer}\n{Dump(b)}");
        }
    }

    /// <summary>A cell: what it shows ("c" and a character, "p" and the character it is the
    /// right half of, "i" and a place in an image), then colours, underline colour and styles.</summary>
    private static Cell Cell(Line l)
    {
        var c = new Cell { Char = ' ' };
        switch (l.Text())
        {
            case "c":
                var rune = l.Text().EnumerateRunes().First();
                Span<char> units = stackalloc char[2];
                int len = rune.EncodeToUtf16(units);
                c.Char = units[0];
                if (len == 2 && UnicodeWidth.Of(rune) == 1) c.Low = units[1];
                break;
            case "p":
                var wide = l.Text();
                c.WidePad = true;
                c.Char = wide.Length == 2 ? wide[1] : '\0';
                break;
            case "i":
                c.Place = (l.Int() + 1) << 12 | (l.Int() + 1);
                break;
        }
        c.Fg = l.Int();
        c.Bg = l.Int();
        c.UnderlineColor = l.Int();
        int style = l.Int();
        c.Bold = (style & 1) != 0;
        c.Strike = (style & 2) != 0;
        c.Style = (CellStyle)(style >> 2);
        return c;
    }

    internal static string Dump(CellBuffer b)
    {
        var s = new StringBuilder();
        s.Append($"{b.Width}x{b.Height} clipped {(b.Clipped ? 1 : 0)} rows ");
        foreach (bool row in b.RowDirty) s.Append(row ? '1' : '0');
        var cells = b.Raw;
        for (int i = 0; i < cells.Length; i++)
        {
            ref var c = ref cells[i];
            if (i % b.Width == 0) s.Append('\n');
            int style = (c.Bold ? 1 : 0) | (c.Strike ? 2 : 0) | (int)c.Style << 2;
            // Low means something only after a high surrogate (parity/DIVERGENCES.md)
            int low = char.IsHighSurrogate(c.Char) ? c.Low : 0;
            s.Append($"[{(int)c.Char:x} {low:x} {(c.WidePad ? 1 : 0)} {c.Place} {c.Fg} {c.Bg} {c.UnderlineColor} {style}]");
        }
        return s.ToString();
    }
}
