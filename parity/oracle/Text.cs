using System.Text;
using QxTui.Render;

namespace Oracle;

/// <summary>Text in columns, and where characters as seen end.</summary>
internal static class Texts
{
    public static void Run(Script s, Reply r)
    {
        foreach (var l in s.Lines)
            switch (l.Verb)
            {
                case "ellipsize": r.Add(Text.Ellipsize(l.Text(), l.Int())); break;
                case "fit": r.Add(Text.Fit(l.Text(), l.Int(), l.Bool())); break;
                case "wrap":
                    var lines = Text.Wrap(l.Text(), l.Int());
                    r.Add($"{lines.Count}\n{string.Join('\n', lines)}");
                    break;
                case "elements": // the text elements of a text, as their lengths in code points
                    r.Add(Elements(l.Text()));
                    break;
                case "breaks": // what matters to a grapheme boundary, as "from to class" ranges
                    r.Add(Breaks());
                    break;
                case "probe": // every code point from..=to, in the contexts that tell classes apart
                    int first = l.Int(), last = l.Int();
                    var all = new StringBuilder();
                    for (int cp = first; cp <= last; cp++)
                    {
                        if (!Rune.IsValid(cp)) continue;
                        string x = char.ConvertFromUtf32(cp);
                        foreach (var (before, after) in Contexts) all.Append(Elements(before + x + after)).Append(';');
                    }
                    r.Add(all.ToString());
                    break;
                default: throw new ArgumentException(l.Verb);
            }
    }

    private static readonly (string, string)[] Contexts =
    [
        ("a", "a"), ("", "\u0301"), ("\u2764", "\u200D\u2764"), ("\u2764\u200D", ""), ("\U0001F1E6", "\U0001F1E6"),
        ("\u1100", "\u1100"), ("\u1161", "\u1161"), ("\u11A8", "\u11A8"), ("\uAC00", "\uAC01"), ("\u0915\u094D", "\u094D\u0915"),
    ];

    private static string Elements(string text)
    {
        var lengths = new StringBuilder();
        for (int i = 0; i < text.Length;)
        {
            int units = System.Globalization.StringInfo.GetNextTextElementLength(text.AsSpan(i));
            lengths.Append(text.AsSpan(i, units).ToString().EnumerateRunes().Count()).Append(' ');
            i += units;
        }
        return lengths.ToString();
    }

    private static bool Joins(string a, string b) =>
        System.Globalization.StringInfo.GetNextTextElementLength(a + b) == a.Length + b.Length;

    private static string ClassOf(int cp)
    {
        if (cp == '\r') return "Cr";
        if (cp == '\n') return "Lf";
        string x = char.ConvertFromUtf32(cp);
        if (!Joins(x, "\u0301")) return "Control";
        if (Joins("a", x))
            return cp == 0x200D ? "Zwj" : Joins("\u2764", x + "\u200D\u2764") ? "Extend" : "SpacingMark";
        if (Joins(x, "a")) return "Prepend";
        if (Joins(x, "\U0001F1E6")) return "RegionalIndicator";
        if (Joins(x, "\u1100")) return "L";
        bool v = Joins(x, "\u1161"), t = Joins(x, "\u11A8");
        if (v && t) return Joins("\u1161", x) ? "V" : "Lv";
        if (t) return Joins("\u1100", x) ? "Lvt" : "T";
        return Joins("\u2764\u200D", x) ? "Pictographic" : "Other";
    }

    private static string Breaks()
    {
        var ranges = new StringBuilder();
        string of = "Other";
        for (int cp = 0, start = 0; cp <= 0x110000; cp++)
        {
            string next = cp <= 0x10FFFF && Rune.IsValid(cp) ? ClassOf(cp) : "Other";
            if (next == of) continue;
            if (of != "Other") ranges.Append($"{start:X} {cp - 1:X} {of}\n");
            (start, of) = (cp, next);
        }
        return ranges.ToString();
    }
}
