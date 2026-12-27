using System.Globalization;
using System.Text;
using System.Text.RegularExpressions;

namespace Oracle;

internal static class Chars
{
    // every UTF-16 unit: what the text tools ask of a char
    public static void Run(Script s, Reply r)
    {
        var classes = new StringBuilder(0x10000);
        var lower = new StringBuilder();
        var words = new StringBuilder(0x10000);
        var word = new Regex(@"\w", RegexOptions.CultureInvariant);
        for (int i = 0; i < 0x10000; i++)
        {
            char c = (char)i;
            classes.Append(char.IsUpper(c) ? 'U' : char.IsLower(c) ? 'l' : char.IsLetter(c) ? 'L'
                : char.IsDigit(c) ? 'd' : char.IsWhiteSpace(c) ? 's' : '.');
            words.Append(word.IsMatch(c.ToString()) ? 'w' : '.');
            if (char.ToLowerInvariant(c) != c)
                lower.Append(CultureInfo.InvariantCulture, $"{i:x}>{(int)char.ToLowerInvariant(c):x} ");
        }
        r.Add(classes.ToString());
        r.Add(lower.ToString());
        r.Add(words.ToString());
    }
}
