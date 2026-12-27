using System.Globalization;
using System.Text;
using QxTui.Core;
using QxTui.Render;

namespace Oracle;

internal static class Markdowns
{
    // "md width text": natural width, then every line with its pieces
    // "link line column": the url under it
    // "paint theme code codeBg bg bufW bufH x y clipX clipY clipW clipH first rows"
    public static void Run(Script s, Reply r)
    {
        MarkdownLayout? layout = null;
        foreach (var l in s.Lines)
        {
            switch (l.Verb)
            {
                case "md":
                {
                    int width = l.Int();
                    var doc = Markdown.Parse(l.Text());
                    layout = doc.Layout(width);
                    var sb = new StringBuilder();
                    sb.Append(CultureInfo.InvariantCulture, $"{doc.NaturalWidth} {(doc.IsEmpty ? 1 : 0)} {layout.Width}\n");
                    foreach (var line in layout.Lines)
                    {
                        sb.Append(CultureInfo.InvariantCulture, $"{line.Width},{(line.CodeBlock ? 1 : 0)}:");
                        foreach (var p in line.Pieces)
                            sb.Append(CultureInfo.InvariantCulture, $"<{p.Text}|{(int)p.Attr}|{(int)p.Token}|{p.Url ?? "-"}|{p.Level}>");
                        sb.Append('\n');
                    }
                    r.Add(sb.ToString());
                    break;
                }
                case "link":
                    r.Add(layout!.LinkAt(l.Int(), l.Int()) ?? "-");
                    break;
                case "paint":
                {
                    var theme = ThemeFile.BuiltIn(l.Text())!;
                    int code = l.Int(), codeBg = l.Int(), bg = l.Int();
                    if (code >= 0) theme = theme.With("markdown.code", code);
                    if (codeBg >= 0) theme = theme.With("markdown.codeBlock", codeBg);
                    using var buffer = new CellBuffer(l.Int(), l.Int());
                    int x = l.Int(), y = l.Int();
                    var clip = new RenderClip(l.Int(), l.Int(), l.Int(), l.Int());
                    int first = l.Int(), rows = l.Int();
                    buffer.ClearDirty();
                    layout!.Paint(buffer, clip, x, y, first, rows, theme, bg);
                    r.Add(Buffers.Dump(buffer));
                    break;
                }
                default: throw new InvalidOperationException("no such verb: " + l.Verb);
            }
        }
    }
}
