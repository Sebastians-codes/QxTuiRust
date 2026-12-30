using System.Globalization;
using System.Text;
using QxTui.Core;
using QxTui.Render;

namespace Oracle;

/// <summary>Themes: built role by role or read from a file, then asked everything.</summary>
public static class Themes
{
    public static void Run(Script script, Reply reply)
    {
        var theme = Theme.Night;
        foreach (var l in script.Lines)
        {
            switch (l.Verb)
            {
                case "base": theme = Named(l.Text())!; break;
                case "role": theme = Role(theme, l.Int(), l.Int()); break;
                case "syntax":
                {
                    var s = theme.Syntax ?? new SyntaxColors(1, 2, 3, 4, 5, 6, 7, 8);
                    theme = theme with { Syntax = Set(s, l.Int(), l.Text()) };
                    break;
                }
                case "plain": theme = theme with { Syntax = null }; break;
                case "custom": theme = theme.With(l.Text(), l.Int()); break;
                case "look":
                    theme = theme with
                    {
                        CurrentRow = (RowMark)l.Int(),
                        Scrollbar = (ScrollbarStyle)l.Int(),
                        ShadowStyle = (ShadowStyle)l.Int(),
                        Glyphs = l.Int() switch
                        {
                            0 => ControlGlyphs.Classic,
                            1 => ControlGlyphs.Shapes,
                            _ => new ControlGlyphs(l.Text(), l.Text(), l.Text(), l.Text()),
                        },
                    };
                    break;
                case "dump": reply.Add(Dump(theme)); break;
                case "write": reply.Add(Written(theme, l.More ? l.Text() : null)); break;
                case "parse":
                {
                    string json = l.Text(), fallback = l.Text();
                    var mine = Theme.NightRgb with { Accent = Color.Rgb(1, 2, 3) };
                    // no code colours, and a role left to the terminal
                    var bare = Theme.Night with { Syntax = null, Dim = -1 };
                    Theme? Resolve(string n) => n == "mine" ? mine : n == "bare" ? bare : null;
                    var other = fallback == "-" ? null : Named(fallback);
                    var r = ThemeFile.Parse(json, Resolve, other);
                    // the parser's own words for what is wrong are not the port's
                    var problems = r.Problems.Select(p => p.StartsWith("not JSON: ", StringComparison.Ordinal) ? "not JSON" : p);
                    reply.Add(string.Join("\n", problems));
                    reply.Add($"{Or(r.Name)}|{Or(r.Base)}|{(r.Theme is null ? "none" : "theme")}");
                    if (r.Theme is { } t)
                    {
                        var from = r.Base is { } b ? Resolve(b) ?? Named(b) : null;
                        theme = (from ?? other ?? Theme.NightRgb).Syntax is null ? Unchanged(t) : t;
                    }
                    break;
                }
                case "color":
                {
                    bool ok = ThemeFile.TryParseColor(l.Text(), out int c);
                    reply.Add(ok ? c.ToString(CultureInfo.InvariantCulture) : "no");
                    break;
                }
                case "format": reply.Add(ThemeFile.Format(l.Int())); break;
                default: throw new InvalidOperationException(l.Verb);
            }
        }
    }

    // parity/DIVERGENCES.md: an unset field and brackets without a list are written too
    private static string Written(Theme t, string? name)
    {
        string text = ThemeFile.Write(t with { Field = t.Field ?? t.PanelBg }, name);
        if (t.Syntax is { Brackets.Length: > 0 }) return text;
        int[] brackets = t.Syntax is { } s
            ? [s.Bracket(0), s.Bracket(1), s.Bracket(2), s.Bracket(3)]
            : [t.Warning, t.Accent, t.Success];
        string line = $"    \"syntax.brackets\": [{string.Join(", ", brackets.Select(c => $"\"{ThemeFile.Format(c)}\""))}]";
        var last = Enum.GetValues<TokenKind>()[^1];
        int end = text.IndexOf('\n', text.IndexOf($"    \"{Theme.SyntaxRole(last)}\":", StringComparison.Ordinal));
        return text[end - 1] == ',' ? text.Insert(end + 1, line + ",\n") : text.Insert(end, ",\n" + line);
    }

    // parity/DIVERGENCES.md: code colours set down from a theme without them paint as it did
    private static Theme Unchanged(Theme t)
    {
        if (t.Syntax is not { } set) return t;
        var was = t with { Syntax = null };
        if (set.Brackets is not { Length: > 0 })
            t = t with { Syntax = set with { Brackets = [t.Warning, t.Accent, t.Success] } };
        foreach (var kind in Enum.GetValues<TokenKind>())
        {
            int color = was.SyntaxColor(kind);
            if (t.SyntaxColor(kind) == color) continue;
            var s = t.Syntax!;
            SyntaxColors? changed = color < 0 ? null : kind switch
            {
                TokenKind.Constant => s with { Constant = color },
                TokenKind.Directive => s with { Directive = color },
                TokenKind.Escape => s with { Escape = color },
                TokenKind.Tag => s with { Tag = color },
                TokenKind.Attribute => s with { Attribute = color },
                TokenKind.Heading => s with { Heading = color },
                TokenKind.DocComment => s with { DocComment = color },
                TokenKind.Marker => s with { Marker = color },
                TokenKind.Link => s with { Link = color },
                _ => null,
            };
            t = changed is null ? t.With(Theme.SyntaxRole(kind), color) : t with { Syntax = changed };
        }
        return t;
    }

    private static string Or(string? s) => s is null ? "-" : $"[{s}]";

    private static Theme? Named(string name) => ThemeFile.BuiltIn(name);

    private static Theme Role(Theme t, int role, int c) => role switch
    {
        0 => t with { Border = c },
        1 => t with { Title = c },
        2 => t with { Text = c },
        3 => t with { Dim = c },
        4 => t with { Faint = c },
        5 => t with { Accent = c },
        6 => t with { Success = c },
        7 => t with { Warning = c },
        8 => t with { Danger = c },
        9 => t with { PanelBg = c },
        10 => t with { Field = c },
        _ => t with { Shadow = c },
    };

    private static SyntaxColors Set(SyntaxColors s, int which, string word)
    {
        int? v = word == "-" ? null : int.Parse(word, CultureInfo.InvariantCulture);
        return which switch
        {
            0 => s with { Keyword = v ?? -1 },
            1 => s with { Function = v ?? -1 },
            2 => s with { String = v ?? -1 },
            3 => s with { Number = v ?? -1 },
            4 => s with { Comment = v ?? -1 },
            5 => s with { Type = v ?? -1 },
            6 => s with { Property = v ?? -1 },
            7 => s with { Variable = v ?? -1 },
            8 => s with { Constant = v },
            9 => s with { Directive = v },
            10 => s with { Escape = v },
            11 => s with { Tag = v },
            12 => s with { Attribute = v },
            13 => s with { Heading = v },
            14 => s with { Operator = v },
            15 => s with { Punctuation = v },
            16 => s with { DocComment = v },
            17 => s with { Marker = v },
            18 => s with { Link = v },
            19 => s with { Inserted = v },
            20 => s with { Deleted = v },
            21 => s with { Control = v },
            22 => s with { Jump = v },
            23 => s with { Brackets = v is { } b ? [b, b + 1, b + 2] : null },
            _ => s with { ItalicComments = v is > 0 },
        };
    }

    private static string Dump(Theme t)
    {
        var b = new StringBuilder();
        foreach (ThemeRole role in Enum.GetValues<ThemeRole>()) b.Append(t.Get(role)).Append(' ');
        b.Append($"| {t.Field?.ToString() ?? "-"} {t.Shadow?.ToString() ?? "-"} {(int)t.CurrentRow} {(int)t.Scrollbar} {(int)t.ShadowStyle} {(int)t.KeyHints} ");
        b.Append($"{t.Glyphs.CheckOn} {t.Glyphs.CheckOff} {t.Glyphs.RadioOn} {t.Glyphs.RadioOff} |");
        foreach (var (k, v) in (t.Custom ?? new Dictionary<string, int>()).OrderBy(p => p.Key, StringComparer.Ordinal))
            b.Append($" {k}={v}");
        b.Append(" |");
        foreach (TokenKind kind in Enum.GetValues<TokenKind>())
        {
            b.Append(' ').Append(t.SyntaxColor(kind));
            if (t.Syntax is { } s) b.Append('/').Append((int)s.Style(kind));
            if (SyntaxColors.Bold(kind)) b.Append('b');
        }
        if (t.Syntax is { } syntax)
            foreach (int depth in (int[])[int.MinValue, -5, -1, 0, 1, 2, 3, 4, 7, int.MaxValue])
                b.Append(" d").Append(syntax.Bracket(depth));
        b.Append(" |");
        for (int state = 0; state < 16; state++)
        {
            var c = t.Control((WidgetState)state, (ThemeRole)(state % 11), (ThemeRole)((state * 7 + 3) % 11));
            bool filled = (state & (int)(WidgetState.Pressed | WidgetState.Disabled)) == (int)WidgetState.Pressed;
            b.Append($" {(filled ? InkOn(c.Bg, c.Fg) : c.Fg)},{c.Bg},{c.Border}");
        }
        foreach (bool current in (bool[])[false, true])
        {
            var (fg, bg, bar) = t.RowColors(current, 99);
            bool filled = current && t.CurrentRow == RowMark.Fill;
            b.Append($" {(filled ? InkOn(bg, fg) : fg)},{bg},{(bar ? 1 : 0)}");
        }
        b.Append(' ').Append(t.Get("git.add", ThemeRole.Title));
        return b.ToString();
    }

    /// <summary>The ink agreed for a coloured fill: white where the original's near black reads
    /// worse, else the original's (parity/DIVERGENCES.md, "Theme files").</summary>
    private static int InkOn(int fill, int ink)
    {
        const int white = 231;
        if (fill < 16) return ink;
        double on = Light(fill) + 0.05;
        double dark = Math.Max(on, Light(ink) + 0.05) / Math.Min(on, Light(ink) + 0.05);
        return (Light(white) + 0.05) / on > dark ? white : ink;
    }

    private static double Light(int color)
    {
        var (r, g, b) = Rgb(color);
        return 0.2126 * Of(r) + 0.7152 * Of(g) + 0.0722 * Of(b);

        static double Of(int channel)
        {
            double v = channel / 255.0;
            return v <= 0.04045 ? v / 12.92 : Math.Pow((v + 0.055) / 1.055, 2.4);
        }
    }

    private static (int R, int G, int B) Rgb(int color)
    {
        if (Color.IsRgb(color)) return (Color.R(color), Color.G(color), Color.B(color));
        if (color >= 232) return (8 + (color - 232) * 10, 8 + (color - 232) * 10, 8 + (color - 232) * 10);
        int c = color - 16;
        return (Step(c / 36), Step(c / 6 % 6), Step(c % 6));

        static int Step(int level) => level == 0 ? 0 : 55 + level * 40;
    }
}
