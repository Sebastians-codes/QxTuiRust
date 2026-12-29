using System.Buffers;
using System.Text;
using QxTui.Render;
using Rect = QxTui.Layout.Rect;

namespace Oracle;

/// <summary>A renderer and the buffer it renders. "render" answers the frame's bytes and then
/// what the renderer says of it; "lines" the buffer as plain lines; everything else, nothing.</summary>
internal static class Renders
{
    private static readonly string[] Glyphs = [" ", " ", "a", "a", "b", "▀", "█", "中", "😀", "😁", "🎉", "𝓣", "⠿", "é", "─"];

    private static readonly int[] Colours =
        [-1, -1, 0, 7, 42, 255, QxTui.Core.Color.Rgb(1, 2, 3), QxTui.Core.Color.Rgb(255, 0, 0), QxTui.Core.Color.Rgb(9, 9, 9)];

    public static void Cores(Script s, Reply r) => r.Add($"{Environment.ProcessorCount}");

    public static void Run(Script s, Reply r)
    {
        CellBuffer back = null!, snap = null!;
        Renderer renderer = null!;
        var output = new ArrayBufferWriter<byte>();
        foreach (var l in s.Lines)
        {
            // after every write, before the renderer can copy the buffer
            ScrubIfMade(back);
            switch (l.Verb)
            {
                case "new":
                {
                    int w = l.Int(), h = l.Int();
                    back = new CellBuffer(w, h);
                    snap = new CellBuffer(w, h);
                    renderer = new Renderer(w, h, l.Bool());
                    break;
                }
                case "opts":
                    renderer.UseRep = l.Bool();
                    renderer.HardwareScroll = l.Bool();
                    renderer.EraseWithBackground = l.Bool();
                    renderer.ClearScreen = l.Bool();
                    renderer.RelativeRows = l.Bool();
                    break;
                case "text":
                    back.WriteText(l.Int(), l.Int(), l.Text(), l.Int(), l.Int(), l.Bool());
                    break;
                case "fill":
                {
                    int x = l.Int(), y = l.Int(), w = l.Int(), h = l.Int();
                    back.FillRect(x, y, w, h, Cell(l));
                    break;
                }
                case "put":
                {
                    int x = l.Int(), y = l.Int();
                    var cell = Cell(l);
                    if (x >= 0 && y >= 0 && x < back.Width && y < back.Height) back[x, y] = cell;
                    break;
                }
                case "img":
                {
                    int x = l.Int(), y = l.Int(), cols = l.Int(), rows = l.Int(), id = l.Int();
                    var clip = new RenderClip(l.Int(), l.Int(), l.Int(), l.Int());
                    KittyPlaceholder.Put(back, x, y, cols, rows, id, clip, l.Int());
                    break;
                }
                case "move": back.MoveRows(new Rect(l.Int(), l.Int(), l.Int(), l.Int()), l.Int()); break;
                case "noise": Noise(back, (ulong)l.Int(), l.Int()); break;
                case "hint": renderer.ScrollHint(new Rect(l.Int(), l.Int(), l.Int(), l.Int()), l.Int()); break;
                case "caret":
                    renderer.Caret = new Caret(l.Int(), l.Int(), (CaretShape)l.Int(), l.Bool());
                    break;
                case "nocaret": renderer.Caret = null; break;
                case "resize":
                {
                    int w = l.Int(), h = l.Int();
                    back.Resize(w, h, l.Bool());
                    renderer.Resize(w, h);
                    break;
                }
                case "content":
                {
                    int w = l.Int(), h = l.Int();
                    back.Resize(w, h, l.Bool());
                    LinedBlanks.Mark(back); // what it takes for shown is compared with a marked frame
                    renderer.ResizeToContent(back);
                    break;
                }
                case "snap":
                    Mend(back);
                    if (snap.Width != back.Width || snap.Height != back.Height) snap.Resize(back.Width, back.Height);
                    back.Raw.CopyTo(snap.Raw);
                    break;
                case "adopt": renderer.AdoptPrev(snap); break;
                case "resync": renderer.Resync(); break;
                case "request_clear": renderer.RequestClear(); break;
                case "render":
                {
                    Mend(back);
                    output.ResetWrittenCount();
                    var res = renderer.Render(back, output, l.Bool());
                    r.Add(LinedBlanks.Shown(output));
                    r.Add($"{res.BytesWritten} {res.DirtyCells} {res.DamageRects} {(res.FullRepaint ? 1 : 0)} " +
                          $"{(renderer.ResyncPending ? 1 : 0)} {(renderer.ClearPending ? 1 : 0)}");
                    break;
                }
                case "lines":
                    Mend(back);
                    output.ResetWrittenCount();
                    Renderer.WriteLines(back, output, l.Bool());
                    r.Add(LinedBlanks.Shown(output));
                    break;
                default: throw new ArgumentException(l.Verb);
            }
        }
    }

    private static void Mend(CellBuffer b)
    {
        Halve(b);
        LinedBlanks.Mark(b);
    }

    private static void ScrubIfMade(CellBuffer? b)
    {
        if (b is not null) Scrub(b);
    }

    /// <summary>Drops the Low the C# leaves in cells that have no use for it
    /// (parity/DIVERGENCES.md): the port has none, and the diff would see it.</summary>
    private static void Scrub(CellBuffer b)
    {
        foreach (ref var c in b.Raw)
            if (!char.IsHighSurrogate(c.Char)) c.Low = '\0';
    }

    /// <summary>Writes what the port shows for half a wide character in its place
    /// (parity/DIVERGENCES.md): a "?" for a left half without a right one, a blank for a right
    /// half without a left one.</summary>
    private static void Halve(CellBuffer b)
    {
        var cells = b.Raw;
        for (int i = 0; i < cells.Length; i++)
        {
            int x = i % b.Width;
            ref var c = ref cells[i];
            if (c.WidePad)
            {
                if (x > 0 && Wide(cells[i - 1])) continue;
                c.Char = ' ';
                c.WidePad = false;
            }
            else if (Wide(c) && !(x + 1 < b.Width && cells[i + 1].WidePad)) c.Char = '?';
        }
    }

    // a high surrogate without a Low of its own is half of a two-column character
    private static bool Wide(in Cell c) => !c.WidePad && c.Place == 0 &&
        (char.IsHighSurrogate(c.Char) ? c.Low == '\0' : UnicodeWidth.Of(new Rune(c.Char)) == 2);

    private static void Noise(CellBuffer b, ulong seed, int percent)
    {
        var rng = new Bench.Rng(seed);
        for (int y = 0; y < b.Height; y++)
            for (int x = 0; x < b.Width; x++)
            {
                if (rng.Below(100) >= percent) continue;
                var rune = Glyphs[rng.Below(Glyphs.Length)].EnumerateRunes().First();
                int fg = Colours[rng.Below(Colours.Length)];
                int bg = Colours[rng.Below(Colours.Length)];
                int style = rng.Below(8) == 0 ? rng.Below(256) : 0;
                int underline = rng.Below(10) == 0 ? Colours[rng.Below(Colours.Length)] : -1;
                bool wide = UnicodeWidth.Of(rune) == 2;
                if (wide && x + 1 >= b.Width) continue;
                b[x, y] = Make(rune, false, fg, bg, underline, style);
                if (wide) b[++x, y] = Make(rune, true, fg, bg, underline, style);
            }
    }

    /// <summary>"c" or "p" (the right half of), a character, colours, underline colour, styles.</summary>
    private static Cell Cell(Line l)
    {
        bool pad = l.Text() == "p";
        var rune = l.Text().EnumerateRunes().First();
        return Make(rune, pad, l.Int(), l.Int(), l.Int(), l.Int());
    }

    private static Cell Make(Rune rune, bool pad, int fg, int bg, int underline, int style)
    {
        var c = new Cell { Char = ' ', Fg = fg, Bg = bg, UnderlineColor = underline };
        Span<char> units = stackalloc char[2];
        int len = rune.EncodeToUtf16(units);
        if (pad)
        {
            c.WidePad = true;
            c.Char = len == 2 ? units[1] : '\0';
        }
        else
        {
            c.Char = units[0];
            if (len == 2 && UnicodeWidth.Of(rune) == 1) c.Low = units[1];
        }
        c.Bold = (style & 1) != 0;
        c.Strike = (style & 2) != 0;
        c.Style = (CellStyle)(style >> 2);
        return c;
    }
}
