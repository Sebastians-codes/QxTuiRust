using System.Buffers;
using QxTui.Render;
using Color = QxTui.Core.Color;

namespace Oracle;

/// <summary>The renderer's scenes, each at three sizes. A step paints a frame and renders it.
/// The same in crates/parity/src/bench/render.rs.</summary>
internal static class BenchRender
{
    public static Dictionary<string, Func<Step>> Scenes()
    {
        var scenes = new Dictionary<string, Func<Step>>();
        foreach (var (w, h) in new[] { (200, 60), (600, 180), (1920, 540) })
        {
            scenes[$"idle-{w}x{h}"] = () => Idle(w, h);
            scenes[$"one-cell-{w}x{h}"] = () => OneCell(w, h);
            scenes[$"status-{w}x{h}"] = () => Status(w, h);
            scenes[$"side-{w}x{h}"] = () => Side(w, h);
            scenes[$"particles-{w}x{h}"] = () => Particles(w, h);
            scenes[$"scroll-{w}x{h}"] = () => Scroll(w, h);
            scenes[$"code-{w}x{h}"] = () => Code(w, h);
            scenes[$"plasma-{w}x{h}"] = () => Plasma(w, h);
            scenes[$"resize-{w}x{h}"] = () => Resize(w, h);
            scenes[$"chinese-{w}x{h}"] = () => Chinese(w, h);
            scenes[$"picture-{w}x{h}"] = () => Picture(w, h);
        }
        return scenes;
    }

    internal sealed class Screen(int w, int h)
    {
        public readonly CellBuffer Back = new(w, h);
        public readonly Renderer Renderer = new(w, h);
        private readonly ArrayBufferWriter<byte> _out = new(1 << 20);

        public ReadOnlySpan<byte> Render()
        {
            _out.ResetWrittenCount();
            Renderer.Render(Back, _out);
            return _out.WrittenSpan;
        }
    }

    private static readonly string[] Words =
        ["the", "renderer", "writes", "only", "what", "changed", "since", "last", "frame", "and", "a", "terminal",
         "shows", "it", "cursor", "moves", "are", "short", "colours", "kept"];

    private static string[] Lines(int count, int width)
    {
        var rng = new Bench.Rng(5);
        var lines = new string[count];
        for (int i = 0; i < count; i++)
        {
            var line = new System.Text.StringBuilder(new string(' ', rng.Below(4) * 4));
            int length = rng.Below(width);
            while (line.Length < length) line.Append(Words[rng.Below(Words.Length)]).Append(' ');
            lines[i] = line.ToString();
        }
        return lines;
    }

    private static void Page(CellBuffer b, string[] lines, int from)
    {
        b.FillRect(0, 0, b.Width, b.Height, Cell.Empty);
        for (int y = 0; y < b.Height; y++)
            b.WriteText(0, y, lines[(from + y) % lines.Length]);
    }

    private static Step Idle(int w, int h)
    {
        var s = new Screen(w, h);
        Page(s.Back, Lines(500, w), 0);
        return _ => s.Render();
    }

    private static Step OneCell(int w, int h)
    {
        var s = new Screen(w, h);
        Page(s.Back, Lines(500, w), 0);
        return frame =>
        {
            s.Back[frame % w, h / 2] = new Cell { Char = (char)('0' + frame % 10), Fg = 3, Bg = -1 };
            return s.Render();
        };
    }

    /// <summary>A clock in the last row and a spinner in every tenth, the rest stands still.</summary>
    private static Step Status(int w, int h)
    {
        var s = new Screen(w, h);
        Page(s.Back, Lines(500, w), 0);
        return frame =>
        {
            char spinner = "⠋⠙⠹⠸"[frame % 4];
            for (int y = 0; y < h; y += 10) s.Back[2, y] = new Cell { Char = spinner, Fg = 3, Bg = -1 };
            int time = frame * 37;
            for (int x = w - 1; x >= w - 8; x--, time /= 10)
                s.Back[x, h - 1] = new Cell { Char = (char)('0' + time % 10), Fg = -1, Bg = -1 };
            return s.Render();
        };
    }

    /// <summary>A list of 38 columns that scrolls beside text that stands still.</summary>
    private static Step Side(int w, int h)
    {
        var s = new Screen(w, h);
        var text = Lines(500, w - 40);
        var names = Lines(500, 38).Select(name => name.Length > 38 ? name[..38] : name).ToArray();
        for (int y = 0; y < h; y++) s.Back.WriteText(40, y, text[y % text.Length]);
        return frame =>
        {
            s.Back.FillRect(0, 0, 38, h, Cell.Empty);
            for (int y = 0; y < h; y++) s.Back.WriteText(0, y, names[(frame + y) % names.Length]);
            return s.Render();
        };
    }

    private static Step Particles(int w, int h)
    {
        var s = new Screen(w, h);
        var rng = new Bench.Rng(9);
        var at = new (int X, int Y, int Dx, int Dy, int Colour)[500];
        for (int i = 0; i < at.Length; i++)
            at[i] = (rng.Below(w * 16), rng.Below(h * 16), rng.Below(33) - 16, rng.Below(17) - 8,
                     Color.Rgb(rng.Below(256), rng.Below(256), rng.Below(256)));
        return _ =>
        {
            s.Back.Clear();
            for (int i = 0; i < at.Length; i++)
            {
                ref var p = ref at[i];
                p.X += p.Dx;
                p.Y += p.Dy;
                if (p.X < 0 || p.X >= w * 16) { p.Dx = -p.Dx; p.X += 2 * p.Dx; }
                if (p.Y < 0 || p.Y >= h * 16) { p.Dy = -p.Dy; p.Y += 2 * p.Dy; }
                s.Back[p.X / 16, p.Y / 16] = new Cell { Char = '•', Fg = p.Colour, Bg = -1 };
            }
            return s.Render();
        };
    }

    private static Step Scroll(int w, int h)
    {
        var s = new Screen(w, h);
        var lines = Lines(500, w);
        return frame =>
        {
            Page(s.Back, lines, frame);
            return s.Render();
        };
    }

    private static Step Code(int w, int h)
    {
        var s = new Screen(w, h);
        var lines = Lines(500, w);
        int[] colours =
        [
            Color.Rgb(197, 134, 192), Color.Rgb(86, 156, 214), Color.Rgb(206, 145, 120), Color.Rgb(181, 206, 168),
            Color.Rgb(220, 220, 170), Color.Rgb(212, 212, 212), Color.Rgb(106, 153, 85), Color.Rgb(78, 201, 176),
        ];
        int background = Color.Rgb(30, 30, 30);
        return frame =>
        {
            s.Back.FillRect(0, 0, w, h, new Cell { Char = ' ', Fg = -1, Bg = background });
            for (int y = 0; y < h; y++)
            {
                var line = lines[(frame + y) % lines.Length];
                int colour = 0;
                for (int x = 0; x < line.Length && x < w; x++)
                {
                    if (line[x] == ' ') { colour = (colour + 3) % colours.Length; continue; }
                    s.Back[x, y] = new Cell { Char = line[x], Fg = colours[colour], Bg = background, Bold = colour == 1 };
                }
            }
            return s.Render();
        };
    }

    /// <summary>A wave of 0..255 and back, in whole numbers: both sides get the same.</summary>
    private static int Wave(int at)
    {
        int v = at & 511;
        return v < 256 ? v : 511 - v;
    }

    private static Step Plasma(int w, int h)
    {
        var s = new Screen(w, h);
        return frame =>
        {
            for (int y = 0; y < h; y++)
                for (int x = 0; x < w; x++)
                {
                    int a = Wave(x * 5 + frame * 7), b = Wave(y * 11 + frame * 3), c = Wave((x + y) * 3 + frame * 5);
                    s.Back[x, y] = new Cell { Char = '▀', Fg = Color.Rgb(a, b, c), Bg = Color.Rgb(c, a, b) };
                }
            return s.Render();
        };
    }

    private static Step Resize(int w, int h)
    {
        var s = new Screen(w, h);
        var lines = Lines(500, w);
        return frame =>
        {
            int nw = w - frame % 2 * 10, nh = h - frame % 2 * 3;
            s.Back.Resize(nw, nh);
            s.Renderer.Resize(nw, nh);
            Page(s.Back, lines, 0);
            return s.Render();
        };
    }

    /// <summary>Wide characters only, every one changed each frame.</summary>
    private static Step Chinese(int w, int h)
    {
        var s = new Screen(w, h);
        var lines = new[] { "中文字符测试终端", "文中符字试测端终" }
            .Select(part => string.Concat(Enumerable.Repeat(part, w / 8))).ToArray();
        return frame =>
        {
            for (int y = 0; y < h; y++)
                s.Back.WriteText(0, y, lines[(frame + y) % 2]);
            return s.Render();
        };
    }

    /// <summary>A picture in half blocks that moves sideways: every pixel is set, nearly every
    /// one changes.</summary>
    private static Step Picture(int w, int h)
    {
        const int Margin = 256;
        var s = new Screen(w, h);
        var rng = new Bench.Rng(11);
        var image = new int[h * 2 * (w + Margin)];
        for (int y = 0, at = 0; y < h * 2; y++)
            for (int x = 0; x < w + Margin; x++, at++)
            {
                int grain = rng.Below(12);
                image[at] = Color.Rgb(Wave(x) / 2 + 40 + grain, Wave(y + x / 3) / 2 + 60 + grain,
                                      Wave(x / 2 - y) / 2 + 80 + grain);
            }
        var surface = new HalfBlockSurface(s.Back, 0, 0, w, h * 2, Cell.Empty);
        return frame =>
        {
            int from = frame * 3 % Margin;
            for (int y = 0; y < h * 2; y++)
                for (int x = 0; x < w; x++)
                    surface.SetPixel(x, y, image[y * (w + Margin) + from + x]);
            surface.Draw();
            return s.Render();
        };
    }
}
