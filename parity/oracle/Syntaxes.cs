using System.Globalization;
using System.Text;
using System.Text.RegularExpressions;
using QxTui.Render;

namespace Oracle;

internal static class Syntaxes
{
    // languages are told apart by the first of these names that gives them
    private static readonly string[] Names =
    [
        "cs", "c", "js", "go", "rust", "java", "python", "shell", "Dockerfile", "toml", "yaml", "json", "jsonc", "css",
        "xml", "ruby", "php", "sql", "lua", "zig", "swift", "kotlin", "haskell", "elixir", "dart", "powershell", "markdown",
        "diff", "fsharp", "ocaml", "nix", "hcl", "proto", "graphql", "r", "julia", "perl", "nim", "scala",
    ];

    public static void Run(Script s, Reply r)
    {
        SyntaxLanguage? language = null;
        int block = Syntax.Start;
        var tokens = new List<Token>();
        var doc = new List<string>();
        SyntaxLines? lines = null;
        SyntaxLines.Precomputed? done = null;
        foreach (var l in s.Lines)
        {
            var o = new StringBuilder();
            switch (l.Verb)
            {
                case "lang": // a language, or one with rules of its own on top
                    language = Syntax.ForName(l.Text())!;
                    if (l.Bool()) language = language with { Rules = Rules() };
                    block = Syntax.Start;
                    break;
                case "made": // a language of the script's own, with only its comments and blocks
                    var comments = new string[l.Int()];
                    for (int i = 0; i < comments.Length; i++) comments[i] = l.Text();
                    var blocks = new SyntaxBlock[l.Int()];
                    for (int i = 0; i < blocks.Length; i++)
                        blocks[i] = new(l.Text(), l.Text(), l.Bool() ? TokenKind.String : TokenKind.Comment);
                    language = new(comments, blocks, "", []);
                    block = Syntax.Start;
                    break;
                case "line":
                    int start = l.Int();
                    string text = l.Text();
                    Syntax.Tokenize(text, start, language!, ref block, tokens);
                    Write(o, tokens);
                    o.Append('|');
                    if (Syntax.EmbeddedIn(block) is { } inner)
                        o.Append(CultureInfo.InvariantCulture, $"in {Name(inner)} {block % 2} {(block - 65536) / 1024 - 1}");
                    else o.Append(block);
                    break;
                case "path":
                    string path = l.Text();
                    o.Append(Name(Syntax.ForPath(path))).Append('|').Append(Name(Syntax.For(path))).Append('|')
                        .Append(Name(Syntax.ForName(path))).Append('|').Append(SyntaxHighlighter.LanguageFor(path));
                    break;
                case "new": // lines of a text kept highlighted
                    language = Syntax.ForName(l.Text());
                    int columns = l.Int(), sync = l.Int();
                    doc = [];
                    while (l.More) doc.Add(l.Text());
                    lines = new SyntaxLines(language, i => doc[i], doc.Count) { MaxColumns = columns, SyncLines = sync };
                    done = null;
                    break;
                case "edit":
                    int at = l.Int(), removed = l.Int(), added = l.Int();
                    doc.RemoveRange(at + 1, removed);
                    doc[at] = l.Text();
                    for (int i = 0; i < added; i++) doc.Insert(at + 1 + i, l.Text());
                    lines!.Edit(at, removed, added);
                    break;
                case "ensure": lines!.Ensure(l.Int()); break;
                case "window":
                    int first = l.Int(), end = l.Int();
                    lines!.EnsureWindow(first, end, l.Int());
                    break;
                case "advance": o.Append(lines!.Advance(TimeSpan.Zero) ? 1 : 0); break;
                case "snap":
                    var copy = doc.ToArray();
                    done = SyntaxLines.Precompute(language!, i => copy[i], copy.Length, l.Int(), CancellationToken.None);
                    break;
                case "adopt":
                    int unchanged = l.Int();
                    if (done is not null) lines!.Adopt(done, unchanged);
                    break;
                case "get": Write(o, lines![l.Int()]); break;
                default: throw new ArgumentException(l.Verb);
            }
            if (lines is not null) o.Append(CultureInfo.InvariantCulture, $"#{lines.Count},{lines.Valid},{lines.KeptLines}");
            r.Add(o.ToString());
        }
    }

    private static void Write(StringBuilder o, IEnumerable<Token> tokens)
    {
        foreach (var t in tokens) o.Append(CultureInfo.InvariantCulture, $"{t.Start},{t.Length},{(int)t.Kind};");
    }

    private static string Name(SyntaxLanguage? language) =>
        language is null ? "-" : Names.FirstOrDefault(n => ReferenceEquals(Syntax.ForName(n), language)) ?? "?";

    private static SyntaxRule[] Rules() =>
    [
        new(@"\bLog\.\w+", TokenKind.Marker),
        new(@"#(\d+)", TokenKind.Link, Group: 1),
        new(@"\bjira-\d+", TokenKind.Link, InsideText: true, IgnoreCase: true),
        new(@"-\d+", TokenKind.Type, InsideText: true),
    ];
}
