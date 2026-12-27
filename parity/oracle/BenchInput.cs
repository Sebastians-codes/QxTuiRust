using System.Buffers;
using System.Text;
using QxTui.Terminal;

namespace Oracle;

/// <summary>Key parsing: typing, a big paste, a flood of mouse motion and kitty key reports.
/// The same in crates/parity/src/bench/input.rs.</summary>
internal static class BenchInput
{
    public static Dictionary<string, Func<Step>> Scenes() => new()
    {
        ["keys-typing"] = () => Of(Picked(200, Typed, 13)),
        ["keys-paste"] = () => Of(Paste()),
        ["keys-mouse"] = () => Of(Mouse()),
        ["keys-kitty"] = () => Of(Kitty()),
    };

    private static Step Of(string input)
    {
        var bytes = Encoding.UTF8.GetBytes(input);
        var parser = new KeyParser();
        var keys = new List<KeyEvent>(8192);
        var mice = new List<MouseEvent>(8192);
        string? paste = null;
        var written = new ArrayBufferWriter<byte>(1 << 20);
        Bench.Shown = _ =>
        {
            written.ResetWrittenCount();
            Out.Int(written, keys.Count);
            foreach (var k in keys)
            {
                Out.Int(written, (int)k.Key);
                Out.Int(written, k.Char);
                Out.Int(written, (k.Shift ? 1 : 0) | (k.Ctrl ? 2 : 0) | (k.Alt ? 4 : 0));
                Out.Int(written, (int)k.Kind);
                Out.Int(written, k.Base);
            }
            Out.Int(written, mice.Count);
            foreach (var m in mice)
            {
                Out.Int(written, m.X);
                Out.Int(written, m.Y);
                Out.Int(written, m.Button);
                Out.Int(written, (int)m.Kind);
                Out.Int(written, m.Px);
                Out.Int(written, m.Py);
                Out.Int(written, (m.Shift ? 1 : 0) | (m.Ctrl ? 2 : 0) | (m.Alt ? 4 : 0));
            }
            if (paste is not null) written.Advance(Encoding.UTF8.GetBytes(paste, written.GetSpan(paste.Length * 3)));
            return written.WrittenSpan;
        };
        return _ =>
        {
            foreach (byte b in bytes) parser.Feed(b);
            parser.Flush();
            keys.Clear();
            mice.Clear();
            while (parser.TryReadKey(out var k)) keys.Add(k);
            while (parser.TryReadMouse(out var m)) mice.Add(m);
            paste = parser.TryReadPaste(out var text) ? text : null;
            return default;
        };
    }

    private static readonly string[] Typed =
    [
        "a", "b", " ", "e", "th", "å", "ö", "中", "\r", "\t", "\x7f", "\x1b[A", "\x1b[B",
        "\x1b[1;5C", "\x1b[3~", "\x03", "\x1b" + "f", "\x1b[Z",
    ];

    private static string Picked(int count, string[] from, ulong seed)
    {
        var rng = new Bench.Rng(seed);
        var s = new StringBuilder();
        for (int i = 0; i < count; i++) s.Append(from[rng.Below(from.Length)]);
        return s.ToString();
    }

    private static string Paste()
    {
        string[] words = ["fn", " ", "main", "()", " {", "\n    ", "let x = 1;", "räksmörgås", "终端", "\t"];
        var s = new StringBuilder("\x1b[200~");
        int length = s.Length;
        var rng = new Bench.Rng(17);
        while (length < 65536)
        {
            var word = words[rng.Below(words.Length)];
            s.Append(word);
            length += Encoding.UTF8.GetByteCount(word);
        }
        return s.Append("\x1b[201~").ToString();
    }

    private static string Mouse()
    {
        int[] buttons = [35, 35, 35, 32, 0, 64];
        var rng = new Bench.Rng(19);
        var s = new StringBuilder();
        for (int i = 0; i < 500; i++)
        {
            int button = buttons[rng.Below(buttons.Length)];
            int x = 1 + rng.Below(200), y = 1 + rng.Below(60);
            s.Append($"\x1b[<{button};{x};{y}M");
        }
        return s.ToString();
    }

    private static string Kitty()
    {
        int[] codes = [97, 98, 99, 13, 9, 127, 229, 57441, 57442];
        var rng = new Bench.Rng(23);
        var s = new StringBuilder();
        for (int i = 0; i < 300; i++)
        {
            int code = codes[rng.Below(codes.Length)];
            int mods = 1 + rng.Below(8), e = 1 + rng.Below(3);
            s.Append($"\x1b[{code};{mods}:{e}u");
        }
        return s.ToString();
    }
}
