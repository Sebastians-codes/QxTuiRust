using System.Buffers;
using System.Text;
using QxTui.Render;
using Color = QxTui.Core.Color;
using Rect = QxTui.Layout.Rect;

namespace Oracle;

/// <summary>Painting into a buffer, the small painters included. The same in
/// crates/parity/src/bench/paint.rs.</summary>
internal static class BenchPaint
{
    private const int W = 200, H = 60;

    private static readonly string[] Ascii =
        ["the", "renderer", "writes", "only", "what", "changed", "since", "the", "last", "frame"];
    private static readonly string[] Swedish =
        ["räksmörgås", "på", "en", "ö", "är", "något", "för", "sjuttiosju", "sköterskor", "och"];
    private static readonly string[] Chinese =
        ["终端", "只写入", "改变了", "的单元格", "，", "然后", "移动光标", "。", "颜色", "保留"];
    private static readonly string[] Emoji =
        ["👨‍👩‍👧", "family", "👩‍💻", "at", "work", "🏳️‍🌈", "flag", "👨‍🍳", "ok", "🧑‍🚀"];

    public static Dictionary<string, Func<Step>> Scenes() => new()
    {
        ["text-ascii"] = () => Of(Page.Make(Lines(Ascii, " ")), Text),
        ["text-swedish"] = () => Of(Page.Make(Lines(Swedish, " ")), Text),
        ["text-chinese"] = () => Of(Page.Make(Lines(Chinese, "")), Text),
        ["text-emoji"] = () => Of(Page.Make(Lines(Emoji, " ")), Text),
        ["fill"] = () => Of(Page.Make(Lines(Chinese, " ")), Fill),
        ["blend"] = () => Of(Page.Make(Lines(Ascii, " ")), Blend),
        ["clear"] = () => Of(Page.Make(Lines(Ascii, " ")), Clear),
        ["move-rows"] = () => Of(Page.Make(Lines(Ascii, " ")), MoveRows),
        ["blit"] = () => Of(Page.Make(Lines(Chinese, " ")), Blit),
        ["buffer-resize"] = () => Of(Page.Make(Lines(Ascii, " ")), Resize),
        ["boxes"] = () => Of(Page.Make(Lines(Swedish, " ")), Boxes),
        ["key-hints"] = () => Of(Page.Make(Lines(Ascii, " ")), Hints),
        ["status-lines"] = Status,
        ["half-blocks"] = HalfBlocks,
        ["sparklines"] = Sparklines,
        ["bars"] = () => Of(Page.Make(Lines(Ascii, " ")), Bars),
    };

    private sealed class Page
    {
        public required CellBuffer B;
        public required CellBuffer From;
        public required string[] Lines;
        public required Rect[] Rects;

        public static Page Make(string[] lines)
        {
            var from = new CellBuffer(W, H);
            for (int y = 0; y < H; y++) from.WriteText(0, y, lines[y], y % 16);
            var b = new CellBuffer(W, H);
            b.BlitFrom(from, 0, 0, W, H);
            return new Page { B = b, From = from, Lines = lines, Rects = Rects_() };
        }
    }

    private static Step Of(Page p, Action<Page, int> step) => Kept(p.B, frame => step(p, frame));

    private static Step Kept(CellBuffer b, Action<int> step)
    {
        var written = new ArrayBufferWriter<byte>(1 << 20);
        Bench.Shown = _ =>
        {
            written.ResetWrittenCount();
            Cells(b, written);
            return written.WrittenSpan;
        };
        return frame =>
        {
            step(frame);
            return default;
        };
    }

    private static void Cells(CellBuffer b, ArrayBufferWriter<byte> to)
    {
        Out.Int(to, b.Width);
        foreach (bool row in b.RowDirty) Out.Byte(to, row ? 1 : 0);
        foreach (ref readonly var c in b.Raw)
        {
            Out.Short(to, c.Char);
            Out.Short(to, char.IsHighSurrogate(c.Char) ? c.Low : 0);
            Out.Byte(to, c.WidePad ? 1 : 0);
            Out.Int(to, c.Fg);
            Out.Int(to, c.Bg);
            Out.Int(to, (c.Bold ? 1 : 0) | (c.Strike ? 2 : 0) | (int)c.Style << 2);
        }
    }

    private static string[] Lines(string[] words, string between)
    {
        var rng = new Bench.Rng(7);
        var lines = new string[97];
        for (int i = 0; i < lines.Length; i++)
        {
            var line = new StringBuilder();
            for (int n = rng.Below(60); n > 0; n--) line.Append(words[rng.Below(words.Length)]).Append(between);
            lines[i] = line.ToString();
        }
        return lines;
    }

    private static Rect[] Rects_()
    {
        var rng = new Bench.Rng(11);
        var rects = new Rect[200];
        for (int i = 0; i < rects.Length; i++)
        {
            int x = -10 + rng.Below(W + 10), y = -5 + rng.Below(H + 5);
            int w = 1 + rng.Below(59), h = 1 + rng.Below(11);
            rects[i] = new Rect(x, y, w, h);
        }
        return rects;
    }

    private static void Text(Page p, int frame)
    {
        for (int y = 0; y < H; y++)
            p.B.WriteText(0, y, p.Lines[(frame + y) % p.Lines.Length], y % 16, -1, y % 5 == 0);
    }

    private static void Fill(Page p, int frame)
    {
        for (int i = 0; i < p.Rects.Length; i++)
        {
            var r = p.Rects[i];
            p.B.FillRect(r.X, r.Y, r.W, r.H, new Cell { Char = ' ', Fg = -1, Bg = (frame + i) % 250 });
        }
    }

    private static void Blend(Page p, int frame)
    {
        int over = Color.Rgb(frame % 256, 40, 90);
        var cells = p.B.Raw;
        foreach (ref var c in cells) c.Bg = Color.Mix(c.Bg, over, 0.25f);
    }

    private static void Clear(Page p, int frame)
    {
        p.B[frame % W, frame % H] = new Cell { Char = 'x', Fg = -1, Bg = -1 };
        p.B.Clear();
    }

    private static void MoveRows(Page p, int frame)
    {
        int delta = frame % 40 < 20 ? -1 : 1;
        p.B.MoveRows(new Rect(0, 0, W, H), delta);
        p.B.WriteText(0, delta < 0 ? H - 1 : 0, p.Lines[frame % p.Lines.Length]);
    }

    private static void Blit(Page p, int frame)
    {
        for (int i = 0; i < 60; i++)
        {
            var r = p.Rects[i];
            p.B.BlitFrom(p.From, r.X + (frame + i) % 7, r.Y, r.W, r.H);
        }
    }

    private static void Resize(Page p, int frame)
    {
        var (w, h) = frame % 2 == 0 ? (W + 10, H + 4) : (W, H);
        p.B.Resize(w, h, true);
    }

    private static readonly BoxStyle[] Styles = [BoxStyles.Single, BoxStyles.Double, BoxStyles.Rounded, BoxStyles.Heavy];

    private static void Boxes(Page p, int frame)
    {
        for (int i = 0; i < 80; i++)
        {
            var r = p.Rects[i];
            var name = i % 2 == 0 ? "Renderer settings" : "Inställningar åäö";
            Box.Draw(p.B, r.X, r.Y, r.W, r.H, Styles[i % 4], (frame + i) % 16, name, 3, true);
        }
    }

    private static readonly string[] HintTexts =
        ["ctrl+s save", "ctrl+shift+p", "enter", "g g", "alt+left alt+right", "shift+tab esc f5 pageup"];

    private static void Hints(Page p, int frame)
    {
        var clip = new RenderClip(0, 0, W, H);
        for (int y = 0; y < H; y++)
        {
            var style = y % 2 == 0 ? KeyHintStyle.Text : KeyHintStyle.Caps;
            int x = 0;
            for (int i = 0; i < 8; i++)
                x += KeyHints.Draw(p.B, clip, x, y, HintTexts[(y + i) % HintTexts.Length], style, 7, -1, frame % 8) + 2;
        }
    }

    private static StatusItem[] Items(string[] texts) =>
        [.. texts.Select((text, i) => new StatusItem(text, i + 1, -1, i == 0, i % 3, i % 2 == 0) { MinWidth = 4 })];

    private static Step Status()
    {
        var b = new CellBuffer(W, H);
        var left = Items(["NORMAL", "src/render/buffer.rs", "räksmörgås 设置", "+12"]);
        var right = Items(["Ln 120, Col 7", "UTF-8", "rust"]);
        var clip = new RenderClip(0, 0, W, H);
        return Kept(b, frame =>
        {
            for (int y = 0; y < H; y++)
                StatusLine.Paint(b, clip, 0, y, 20 + (frame + y * 3) % 180, left, right, 236, 7, 2);
        });
    }

    private static Step HalfBlocks()
    {
        var b = new CellBuffer(W, H);
        var surface = new HalfBlockSurface(b, 0, 0, W, H, Cell.Empty);
        return Kept(b, frame =>
        {
            for (int y = 0; y < surface.PixelHeight; y++)
                for (int x = 0; x < surface.PixelWidth; x++)
                {
                    int v = ((x + frame) / 3 + y / 2) % 5;
                    surface.SetPixel(x, y, v == 0 ? -1 : v * 40);
                }
            surface.Draw();
        });
    }

    private static Step Sparklines()
    {
        var b = new CellBuffer(W, H);
        var history = new RingHistory(400);
        var rng = new Bench.Rng(3);
        var clip = new RenderClip(0, 0, W, H);
        return Kept(b, frame =>
        {
            history.Push(rng.Below(1000) / 10.0f);
            for (int y = 0; y < H; y++)
                SparklinePainter.Draw(b, clip, y % 7, y, 180, history, 2, 0f, 1f, frame % 10 / 10.0f);
        });
    }

    private static void Bars(Page p, int frame)
    {
        var clip = new RenderClip(0, 0, W, H);
        for (int y = 0; y < H; y++)
            for (int column = 0; column < 4; column++)
                BarPainter.Draw(p.B, clip, column * 50, y, 48, (frame + y * 7 + column * 31) % 101 / 100.0f, 4, '█', '░', 238);
    }
}
