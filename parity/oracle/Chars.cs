using System.Globalization;
using System.Text;

namespace Oracle;

internal static class Chars
{
    // every UTF-16 unit: what the text tools ask of a char
    public static void Run(Script s, Reply r)
    {
        var classes = new StringBuilder(0x10000);
        var lower = new StringBuilder();
        for (int i = 0; i < 0x10000; i++)
        {
            char c = (char)i;
            classes.Append(char.IsUpper(c) ? 'U' : char.IsLower(c) ? 'l' : char.IsLetter(c) ? 'L'
                : char.IsDigit(c) ? 'd' : char.IsWhiteSpace(c) ? 's' : '.');
            if (char.ToLowerInvariant(c) != c)
                lower.Append(CultureInfo.InvariantCulture, $"{i:x}>{(int)char.ToLowerInvariant(c):x} ");
        }
        r.Add(classes.ToString());
        r.Add(lower.ToString());
    }
}
