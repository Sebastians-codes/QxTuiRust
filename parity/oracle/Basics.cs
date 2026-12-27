using System.Text;
using QxTui.Render;
using C = QxTui.Core.Color;

namespace Oracle;

internal static class Basics
{
    public static void Color(Script s, Reply r)
    {
        foreach (var l in s.Lines)
            r.Add(l.Verb switch
            {
                "mix" => $"{C.Mix(l.Int(), l.Int(), l.Float())}",
                "luma" => $"{C.Luma(l.Int())}",
                _ => throw new ArgumentException(l.Verb),
            });
    }

    public static void Width(Script s, Reply r)
    {
        foreach (var l in s.Lines)
            switch (l.Verb)
            {
                case "text": r.Add($"{UnicodeWidth.OfText(l.Text())}"); break;
                case "range": // every code point from..=to: its width, one digit each
                    int from = l.Int(), to = l.Int();
                    var digits = new StringBuilder();
                    for (int cp = from; cp <= to; cp++)
                        digits.Append(Rune.IsValid(cp) ? (char)('0' + UnicodeWidth.Of(new Rune(cp))) : '-');
                    r.Add(digits.ToString());
                    break;
                default: throw new ArgumentException(l.Verb);
            }
    }
}
