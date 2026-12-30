using System.Buffers;
using QxTui.Core;
using QxTui.Render;

namespace Oracle;

/// <summary>Themes: a theme file read, and a theme asked for colours. The same in
/// crates/parity/src/bench/theme.rs.</summary>
internal static class BenchTheme
{
    private const string Json = """
        {
            // a theme with something of everything
            "name": "bench",
            "base": "nightRgb",
            "colors": {
                "border": "#444c56", "title": "#539bf5", "text": "#adbac7", "dim": "#768390",
                "faint": "#373e47", "accent": "#6cb6ff", "success": "#57ab5a", "warning": "#c69026",
                "danger": "#e5534b", "panel": "#22272e", "field": "#2d333b", "shadow": "#1c2128",
                "syntax.keyword": "#f47067", "syntax.function": "#dcbdfb", "syntax.string": "#96d0ff",
                "syntax.number": 75, "syntax.comment": "@dim", "syntax.type": "@warning",
                "syntax.brackets": ["#f69d50", "#dcbdfb", "#8ddb8c"],
                "gutter": "#636e7b", "badge": "@accent", "search": 214
            },
            "currentRow": "bar",
            "scrollbar": "solid",
            "italicComments": true,
        }
        """;

    private static readonly ThemeRole[] Roles = Enum.GetValues<ThemeRole>();

    public static Dictionary<string, Func<Step>> Scenes() => new()
    {
        ["theme-parse"] = () => Of(Read),
        ["theme-lookup"] = () => Of(Lookup),
    };

    private sealed class Asked
    {
        public Theme Theme = ThemeFile.Parse(Json, _ => null, null).Theme!;
        public int Sum;
        public int Problems;
    }

    private static Step Of(Action<Asked, int> step)
    {
        var a = new Asked();
        var written = new ArrayBufferWriter<byte>(1024);
        Bench.Shown = _ =>
        {
            written.ResetWrittenCount();
            Out.Int(written, a.Sum);
            Out.Int(written, a.Problems);
            foreach (var role in Roles) Out.Int(written, a.Theme.Get(role));
            return written.WrittenSpan;
        };
        return frame =>
        {
            step(a, frame);
            return default;
        };
    }

    private static void Read(Asked a, int frame)
    {
        for (int i = 0; i < 20; i++)
        {
            var parsed = ThemeFile.Parse(Json, _ => null, null);
            a.Problems = parsed.Problems.Count;
            a.Theme = parsed.Theme!;
        }
    }

    private static readonly TokenKind[] Kinds = Enum.GetValues<TokenKind>();
    private static readonly string[] Names = ["gutter", "badge", "search", "missing"];

    private static void Mix(ref int sum, int v) => sum = unchecked(sum * 31 + v);

    private static void Lookup(Asked a, int frame)
    {
        var t = a.Theme;
        int sum = a.Sum;
        for (int i = 0; i < 100; i++)
        {
            foreach (var role in Roles) Mix(ref sum, t.Get(role));
            foreach (var kind in Kinds) Mix(ref sum, t.SyntaxColor(kind));
            Mix(ref sum, t.Syntax!.Bracket(frame + i));
            for (int state = 0; state < 16; state++)
            {
                var c = t.Control((WidgetState)state, Roles[(state + 1) % 11], ThemeRole.PanelBg);
                Mix(ref sum, c.Fg);
                Mix(ref sum, c.Bg);
                Mix(ref sum, c.Border);
            }
            var (fg, bg, _) = t.RowColors(i % 2 == 0, t.Dim);
            Mix(ref sum, fg);
            Mix(ref sum, bg);
            foreach (var name in Names) Mix(ref sum, t.Get(name, ThemeRole.Dim));
        }
        a.Sum = sum;
    }
}
