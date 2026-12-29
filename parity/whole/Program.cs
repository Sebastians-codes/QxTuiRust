// The program of the whole-package timing (scripts/whole): the twin of
// crates/qxtui/examples/whole.rs, the same scenes with the same content.
using System.Globalization;
using System.IO.Compression;
using System.Text;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Render;
using QxTui.Terminal;
using QxTui.Widgets;

var scene = args[0];
var hz = double.Parse(args[1], CultureInfo.InvariantCulture);
var state = new Shared { Scene = scene };

using var terminal = new PosixTerminal();
var root = new Container();
root.Node.Direction = FlexDirection.Column;
var header = new Header(state);
header.Node.Height = 1;
root.AddChild(header);
var body = new Body(state);
Widget middle = body;
TreeView? tree = null;
if (scene == "hover")
{
    var top = new TreeNode("items");
    for (int i = 1; i <= 200; i++) top.Add($"item {i}: {Text.Words[i % 12]}");
    tree = new TreeView(top) { ShowRoot = false };
    middle = tree;
}
middle.Node.Grow = 1;
root.AddChild(middle);
var footer = new Footer(state);
footer.Node.Height = 1;
root.AddChild(footer);

using var app = new App(terminal, root.Node, targetFps: (int)hz);
app.SetTargetFps(hz);
if (tree is not null) app.Focus(tree);
// pictures by kitty's protocol where the terminal takes them, as a C# video program sends them
app.KittyGraphics = scene == "picture";
app.GraphicsAvailableChanged += () =>
{
    state.Kitty = app.GraphicsAvailable;
    body.Invalidate();
};

app.OnKey = key =>
{
    switch (scene)
    {
        case "keys" or "picture":
            state.Keys++;
            footer.Invalidate();
            break;
        case "scroll" when key.Char == 'j':
            state.Offset++;
            body.Invalidate();
            break;
        case "burst" when key.Char == 'b':
            int from = state.Bursts * Shared.Burst;
            new Thread(() =>
            {
                for (int n = from; n < from + Shared.Burst; n++) app.Post(new Line(n));
            }) { IsBackground = true }.Start();
            break;
        case "popup" when key.Char == 'o':
            var lines = Enumerable.Range(0, 6).Select(n => $"line {n} of a pop-up that can be moved").ToArray();
            app.PushOverlay(new Modal("Pop-up", () => lines, dim: true, chips: [new ChipAction("ok")]));
            break;
        default:
            return false;
    }
    return true;
};
app.OnMessage<Line>(line =>
{
    if (state.Log.Count == Shared.Kept) state.Log.Dequeue();
    state.Log.Enqueue(line.N);
    if ((line.N + 1) % Shared.Burst == 0)
    {
        state.Bursts++;
        footer.Invalidate();
    }
    body.Invalidate();
});
if (scene is "keys" or "picture")
{
    app.Scheduler.Every(TimeSpan.FromSeconds(1.0 / hz), _ =>
    {
        state.Tick++;
        header.Invalidate();
        if (scene == "picture")
        {
            state.Draw();
            if (state.Kitty) app.SendGraphicsFrame(Shared.Image, state.Kittied());
            body.Invalidate();
            footer.Invalidate();
        }
    });
}
File.WriteAllText("size", $"{terminal.Width} {terminal.Height}");
app.Run();

internal sealed record Line(int N);

internal sealed class Shared
{
    public const int Burst = 200_000, Kept = 200, Wide = 640, High = 360;
    public required string Scene;
    public int Tick, Keys, Offset, Bursts;
    public bool Kitty;
    public const int Image = 7;
    private readonly byte[] _rgb = new byte[Wide * High * 3];
    public readonly Queue<int> Log = new();
    /// <summary>Blue first, as the Rust program's.</summary>
    public readonly byte[] Pixels = new byte[Wide * High * 4];

    public void Draw()
    {
        for (int y = 0; y < High; y++)
        {
            var row = Pixels.AsSpan(y * Wide * 4, Wide * 4);
            for (int x = 0; x < Wide; x++)
            {
                uint moved = (uint)(x + Tick * 4);
                row[x * 4] = (byte)(moved / 3);
                row[x * 4 + 1] = (byte)(y * 255 / 360);
                row[x * 4 + 2] = (byte)(moved / 5 + (uint)y);
                row[x * 4 + 3] = 255;
            }
        }
    }

    /// <summary>The frame as kitty's protocol takes it: RGB, deflated, as text in pieces.</summary>
    public byte[] Kittied()
    {
        for (int i = 0, o = 0; i < Pixels.Length; i += 4, o += 3)
            (_rgb[o], _rgb[o + 1], _rgb[o + 2]) = (Pixels[i + 2], Pixels[i + 1], Pixels[i]);
        var packed = new MemoryStream();
        using (var zlib = new ZLibStream(packed, CompressionLevel.Fastest, leaveOpen: true)) zlib.Write(_rgb);
        var text = Convert.ToBase64String(packed.GetBuffer(), 0, (int)packed.Length);
        var command = new StringBuilder(text.Length + text.Length / 100 + 100);
        for (int at = 0; at < text.Length; at += 4096)
        {
            command.Append("\x1b_G");
            if (at == 0) command.Append($"a=T,U=1,i={Image},c=80,r=22,f=24,o=z,s={Wide},v={High},q=2,");
            command.Append(at + 4096 < text.Length ? "m=1;" : "m=0;");
            command.Append(text, at, Math.Min(4096, text.Length - at)).Append("\x1b\\");
        }
        return Encoding.ASCII.GetBytes(command.ToString());
    }
}

internal static class Text
{
    public static readonly string[] Words =
        ["let", "frame", "=", "buffer.diff(&last)", "if", "row", "{", "return", "Some(cell)", "}", "// kept", "width"];
    public static readonly int[] Inks =
    [
        Color.Rgb(198, 120, 221), Color.Rgb(97, 175, 239), Color.Rgb(152, 195, 121),
        Color.Rgb(229, 192, 123), Color.Rgb(171, 178, 191),
    ];
    public static readonly int Back = Color.Rgb(16, 18, 24);
    public static readonly int Front = Color.Rgb(200, 205, 215);

    public static void Line(CellBuffer buffer, Rect at, int y, int n)
    {
        var clip = new RenderClip(at.X, at.Y, at.W, at.H);
        buffer.WriteTextClipped(clip, at.X, at.Y + y, n.ToString("D6"), Inks[4], Back);
        int x = 7 + n % 4 * 4;
        for (uint k = 0; k < 6; k++)
        {
            var word = Words[(int)(unchecked((uint)n * 31 + k * 7) % (uint)Words.Length)];
            buffer.WriteTextClipped(clip, at.X + x, at.Y + y, word, Inks[(n + (int)k) % 5], Back);
            x += word.Length + 1;
        }
    }

    public static void Fill(CellBuffer buffer, int x, int y, int w, int h, int bg) =>
        buffer.FillRect(x, y, w, h, new Cell { Char = ' ', Fg = -1, Bg = bg });
}

internal sealed class Header(Shared state) : Widget
{
    public override void Render(CellBuffer buffer)
    {
        var at = Rect;
        var clip = new RenderClip(at.X, at.Y, at.W, at.H);
        Text.Fill(buffer, at.X, at.Y, at.W, at.H, Text.Back);
        buffer.WriteTextClipped(clip, at.X, at.Y, " ", Text.Front, Color.Rgb(255, 0, 255));
        buffer.WriteTextClipped(clip, at.X + 2, at.Y, "whole package", Text.Front, Text.Back);
        if (state.Scene is not ("keys" or "picture")) return;
        int mover = 30 + state.Tick % Math.Max(1, at.W - 31);
        for (int x = 30; x < at.W - 1; x++)
            buffer.WriteTextClipped(clip, at.X + x, at.Y, x == mover ? "█" : "─", Text.Inks[1], Text.Back);
    }
}

internal sealed class Footer(Shared state) : Widget
{
    public override void Render(CellBuffer buffer)
    {
        var at = Rect;
        var clip = new RenderClip(at.X, at.Y, at.W, at.H);
        Text.Fill(buffer, at.X, at.Y, at.W, at.H, Text.Back);
        if (state.Keys > 0)
        {
            int ground = state.Keys % 2 == 0 ? Color.Rgb(230, 230, 230) : Color.Rgb(230, 120, 40);
            Text.Fill(buffer, at.X + 10, at.Y, 10, 1, ground);
            buffer.WriteTextClipped(clip, at.X + 10, at.Y, $"k{state.Keys}", Text.Back, ground);
        }
        // a colour of its own for each, so that one burst's end isn't taken for the next
        if (state.Bursts > 0)
            Text.Fill(buffer, at.X + 30, at.Y, 10, 1,
                state.Bursts % 2 == 0 ? Color.Rgb(40, 120, 230) : Color.Rgb(40, 200, 80));
        if (state.Scene == "picture")
            buffer.WriteTextClipped(clip, at.X + 50, at.Y, $"t{state.Tick % 1000}", Text.Front, Text.Back);
        buffer.WriteTextClipped(clip, at.X + at.W - 1, at.Y, " ", Text.Front, Color.Rgb(0, 255, 255));
    }
}

internal sealed class Body(Shared state) : Widget
{
    private const int Columns = 80, Rows = 22, Samples = 4;

    public override void Render(CellBuffer buffer)
    {
        var at = Rect;
        Text.Fill(buffer, at.X, at.Y, at.W, at.H, Text.Back);
        if (state.Scene == "burst")
        {
            int y = 0, skip = Math.Max(0, state.Log.Count - at.H);
            foreach (var n in state.Log)
                if (skip-- <= 0) Text.Line(buffer, at, y++, n);
        }
        else if (state.Scene == "picture")
        {
            if (state.Kitty)
                KittyPlaceholder.Put(buffer, at.X, at.Y, Columns, Rows, Shared.Image,
                    new RenderClip(at.X, at.Y, at.W, at.H), Text.Back);
            else
                Blocks(buffer, at);
        }
        else
        {
            for (int y = 0; y < at.H; y++) Text.Line(buffer, at, y, state.Offset + y);
        }
    }

    // the picture as half blocks, the mean of the pixels as the port takes it: what shows where
    // the terminal takes no kitty pictures, and until it has said that it does
    private void Blocks(CellBuffer buffer, Rect at)
    {
        for (int y = 0; y < Math.Min(Rows, at.H); y++)
        for (int x = 0; x < Math.Min(Columns, at.W); x++)
        {
            int top = Mean(x, y * 2), bottom = Mean(x, y * 2 + 1);
            var cell = top == bottom
                ? new Cell { Char = '█', Fg = top, Bg = top }
                : new Cell { Char = '▀', Fg = top, Bg = bottom };
            buffer[at.X + x, at.Y + y] = cell;
        }
    }

    private int Mean(int x, int half)
    {
        var (fromX, wide) = Span(x, Columns, Shared.Wide);
        var (fromY, high) = Span(half, Rows * 2, Shared.High);
        uint r = 0, g = 0, b = 0, seen = 0;
        for (int j = 0; j < Math.Min(high, Samples); j++)
        {
            int py = fromY + (j * 2 + 1) * high / (Math.Min(high, Samples) * 2);
            for (int i = 0; i < Math.Min(wide, Samples); i++)
            {
                int px = fromX + (i * 2 + 1) * wide / (Math.Min(wide, Samples) * 2);
                int o = (py * Shared.Wide + px) * 4;
                b += state.Pixels[o] * 255u;
                g += state.Pixels[o + 1] * 255u;
                r += state.Pixels[o + 2] * 255u;
                seen++;
            }
        }
        return Color.Rgb((int)(r / (seen * 255)), (int)(g / (seen * 255)), (int)(b / (seen * 255)));
    }

    private static (int From, int Count) Span(int n, int parts, int pixels)
    {
        int first = n * pixels / parts;
        return (first, Math.Max(1, (n + 1) * pixels / parts - first));
    }
}
