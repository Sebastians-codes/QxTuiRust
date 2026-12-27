using System.Buffers.Binary;
using System.Globalization;
using System.Text;

namespace Oracle;

/// <summary>A request: the module's name, then lines of words. A word in double quotes is a
/// text, with \\ \" \n \r \t \e and \u{hex} for what can't stand in it.</summary>
public sealed class Script
{
    public string Module { get; }
    public List<Line> Lines { get; } = [];

    public Script(string text)
    {
        var lines = text.Split('\n');
        Module = lines[0];
        foreach (var l in lines.AsSpan(1))
            if (l.Length > 0) Lines.Add(new Line(l));
    }
}

/// <summary>One line, read word by word: <c>fill 0 0 10 2 "x" -1 7</c>.</summary>
public sealed class Line
{
    private readonly List<string> _words = [];
    private int _at = 1;

    public Line(string s)
    {
        int i = 0;
        while (i < s.Length)
        {
            if (s[i] == ' ') { i++; continue; }
            var word = new StringBuilder();
            if (s[i] != '"')
            {
                while (i < s.Length && s[i] != ' ') word.Append(s[i++]);
                _words.Add(word.ToString());
                continue;
            }
            for (i++; s[i] != '"'; i++)
            {
                if (s[i] != '\\') { word.Append(s[i]); continue; }
                switch (s[++i])
                {
                    case 'n': word.Append('\n'); break;
                    case 'r': word.Append('\r'); break;
                    case 't': word.Append('\t'); break;
                    case 'e': word.Append('\x1b'); break;
                    case 'u':
                        int end = s.IndexOf('}', i);
                        word.Append(char.ConvertFromUtf32(int.Parse(s.AsSpan(i + 2, end - i - 2), NumberStyles.HexNumber)));
                        i = end;
                        break;
                    default: word.Append(s[i]); break;
                }
            }
            i++;
            _words.Add(word.ToString());
        }
    }

    /// <summary>What the line does: its first word.</summary>
    public string Verb => _words[0];
    public bool More => _at < _words.Count;
    public string Text() => _words[_at++];
    public int Int() => int.Parse(Text(), CultureInfo.InvariantCulture);
    public float Float() => float.Parse(Text(), CultureInfo.InvariantCulture);
    public bool Bool() => Int() != 0;
}

/// <summary>What a script answered: parts, compared one by one with the port's.</summary>
public sealed class Reply
{
    private readonly List<byte[]> _parts = [];

    public void Add(ReadOnlySpan<byte> part) => _parts.Add(part.ToArray());
    public void Add(string part) => _parts.Add(Encoding.UTF8.GetBytes(part));

    public void WriteTo(Stream output)
    {
        Span<byte> n = stackalloc byte[4];
        BinaryPrimitives.WriteUInt32LittleEndian(n, (uint)_parts.Count);
        output.Write(n);
        foreach (var p in _parts)
        {
            BinaryPrimitives.WriteUInt32LittleEndian(n, (uint)p.Length);
            output.Write(n);
            output.Write(p);
        }
    }
}
