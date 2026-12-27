using System.Globalization;
using System.Text;
using QxTui.Render;

namespace Oracle;

internal static class LineDiffs
{
    // "diff maxCost old.. | new..": lines as numbers
    public static void Run(Script s, Reply r)
    {
        foreach (var l in s.Lines)
        {
            int maxCost = l.Int();
            var a = Lines(l);
            var b = Lines(l);
            var out_ = new StringBuilder();
            foreach (var h in LineDiff.Diff(a, b, maxCost))
                out_.Append(CultureInfo.InvariantCulture, $"{h.OldStart},{h.OldCount},{h.NewStart},{h.NewCount} ");
            r.Add(out_.ToString());
        }
    }

    private static int[] Lines(Line l)
    {
        var lines = new int[l.Int()];
        for (int i = 0; i < lines.Length; i++) lines[i] = l.Int();
        return lines;
    }
}
