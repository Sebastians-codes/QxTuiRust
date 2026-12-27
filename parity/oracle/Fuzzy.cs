using System.Globalization;
using System.Text;
using QxTui.Core;

namespace Oracle;

internal static class Fuzz
{
    public static void Run(Script s, Reply r)
    {
        foreach (var l in s.Lines)
            switch (l.Verb)
            {
                case "score":
                    int room = l.Int();
                    r.Add(Score(l.Text(), l.Text(), room));
                    break;
                case "long": // a text too long to spell out: head, fill repeated, tail
                    room = l.Int();
                    string head = l.Text(), fill = l.Text();
                    var text = new StringBuilder(head).Insert(head.Length, fill, l.Int()).Append(l.Text());
                    r.Add(Score(text.ToString(), l.Text(), room));
                    break;
                default: throw new ArgumentException(l.Verb);
            }
    }

    private static string Score(string text, string query, int room)
    {
        var at = new int[room];
        int score = Fuzzy.Score(text, query, at, out int n);
        // a C# bug the port does not copy (parity/DIVERGENCES.md): a term scoring below 0 reads
        // as no match
        if (score < 0 && Present(text, query)) return "lost";
        var out_ = new StringBuilder().Append(CultureInfo.InvariantCulture, $"{score}:");
        // the port names characters by their first byte, and names each once
        var starts = new int[text.Length];
        for (int i = 0, bytes = 0; i < text.Length; i++)
        {
            bool second = i > 0 && char.IsSurrogatePair(text[i - 1], text[i]);
            starts[i] = second ? starts[i - 1] : bytes;
            bytes += second ? 0 : char.IsHighSurrogate(text[i]) ? 4 : Encoding.UTF8.GetByteCount(text.AsSpan(i, 1));
        }
        for (int i = 0, last = -1; i < n; i++)
            if (starts[at[i]] != last)
                out_.Append(CultureInfo.InvariantCulture, $" {last = starts[at[i]]}");
        return out_.ToString();
    }

    // every term's letters in order, with the query's smart case
    private static bool Present(string text, string query)
    {
        bool exact = query.Any(char.IsUpper);
        foreach (var term in query.Split(' ', StringSplitOptions.RemoveEmptyEntries))
        {
            int j = 0;
            foreach (char t in text)
                if (j < term.Length && (exact ? t == term[j] : char.ToLowerInvariant(t) == char.ToLowerInvariant(term[j])))
                    j++;
            if (j < term.Length) return false;
        }
        return true;
    }
}
