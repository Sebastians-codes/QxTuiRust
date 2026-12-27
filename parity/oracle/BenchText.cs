using System.Buffers;
using System.Buffers.Binary;
using System.Text;
using QxTui.Core;
using QxTui.Render;

namespace Oracle;

/// <summary>The text tools' scenes. A step does one piece of work and writes what came of it.
/// The same in crates/parity/src/bench/text.rs.</summary>
internal static class BenchText
{
    public static void Add(Dictionary<string, Func<Step>> scenes)
    {
        scenes["fuzzy-paths"] = FuzzyPaths;
        scenes["fuzzy-swedish"] = FuzzySwedish;
        scenes["diff-edits"] = () => Diff(6);
        scenes["diff-scattered"] = () => Diff(200);
        scenes["diff-different"] = Rewritten;
        scenes["syntax-file-cs"] = () => SyntaxFile("cs", CsLines);
        scenes["syntax-file-rust"] = () => SyntaxFile("rust", RustLines);
        scenes["syntax-file-markdown"] = () => SyntaxFile("markdown", MarkdownLines);
        scenes["syntax-edit"] = () => SyntaxEdit("    var total = count + 1; // TODO ", "    var total = count + 12; // TODO ");
        scenes["syntax-comment"] = () => SyntaxEdit("    var x = 1; /* open", "    var x = 1;");
        scenes["syntax-near-misses"] = NearMisses;
        scenes["markdown-layout"] = MarkdownLayoutScene;
        scenes["markdown-scroll-200x60"] = MarkdownScroll;
        foreach (var (name, words) in Texts)
        {
            scenes[$"wrap-{name}"] = () => Wrap(words, name == "emoji");
            scenes[$"ellipsize-{name}"] = () => Ellipsize(words);
        }
    }

    private static readonly (string, string[])[] Texts =
    [
        ("ascii", ["the", "renderer", "writes", "only", "what", "changed", "since", "the", "last", "frame"]),
        ("swedish", ["räksmörgås", "på", "en", "ö", "är", "något", "för", "sjuttiosju", "sköterskor", "och"]),
        ("chinese", ["终端", "只写入", "改变了", "的单元格", "，", "然后", "移动光标", "。", "颜色", "保留"]),
        ("emoji", ["👨‍👩‍👧", "family", "👩‍💻", "at", "work", "🏳️‍🌈", "flag", "👨‍🍳", "ok", "🧑‍🚀"]),
    ];

    private static void Put(ArrayBufferWriter<byte> o, int v)
    {
        BinaryPrimitives.WriteInt32LittleEndian(o.GetSpan(4), v);
        o.Advance(4);
    }

    private static void Put(ArrayBufferWriter<byte> o, ReadOnlySpan<char> text)
    {
        Encoding.UTF8.GetBytes(text, o);
        o.GetSpan(1)[0] = (byte)'\n';
        o.Advance(1);
    }

    private static string[] Made(int count, string[] from, int most, string between, ulong seed)
    {
        var rng = new Bench.Rng(seed);
        var made = new string[count];
        var line = new StringBuilder();
        for (int i = 0; i < count; i++)
        {
            line.Clear();
            for (int n = 1 + rng.Below(most); n > 0; n--)
            {
                if (line.Length > 0) line.Append(between);
                line.Append(from[rng.Below(from.Length)]);
            }
            made[i] = line.ToString();
        }
        return made;
    }

    private static readonly string[] Parts =
        ["src", "render", "text", "cell", "buffer", "Markdown", "layout", "widgets", "main", "tests", "diff", "rs", "cs"];

    private static Step FuzzyPaths()
    {
        var paths = Made(2000, Parts, 6, "/", 11);
        string[] queries = ["rend", "cellbuf", "MD", "xyzq", "tx", "srcmain"];
        var o = new ArrayBufferWriter<byte>(1 << 16);
        var at = new int[64];
        return frame =>
        {
            o.ResetWrittenCount();
            string query = queries[frame % queries.Length];
            foreach (var path in paths)
            {
                int score = Fuzzy.Score(path, query, at, out int n);
                if (score < 0) continue;
                Put(o, score);
                for (int i = 0; i < n; i++) Put(o, at[i]);
            }
            return o.WrittenSpan;
        };
    }

    private static Step FuzzySwedish()
    {
        var names = Made(2000, Texts[1].Item2, 5, " ", 12);
        string[] queries = ["rsg", "öar", "sjutt sk", "xyzq", "på", "Å"];
        var o = new ArrayBufferWriter<byte>(1 << 16);
        return frame =>
        {
            o.ResetWrittenCount();
            string query = queries[frame % queries.Length];
            foreach (var name in names) Put(o, Fuzzy.Score(name, query));
            return o.WrittenSpan;
        };
    }

    private static Step Diff(int edits)
    {
        var rng = new Bench.Rng(13);
        var old = new int[5000];
        for (int i = 0; i < old.Length; i++) old[i] = rng.Below(3000);
        var versions = new int[4][];
        for (int v = 0; v < versions.Length; v++)
        {
            var now = new List<int>(old);
            for (int e = 0; e < edits; e++)
            {
                int at = 200 + rng.Below(4000), kind = rng.Below(3);
                if (kind == 0) now[at] = 5000 + e;
                else if (kind == 1) now.Insert(at, 5000 + e);
                else now.RemoveAt(at);
            }
            versions[v] = [.. now];
        }
        return Diffed(old, versions);
    }

    // no line in common: as far as the search goes before giving up
    private static Step Rewritten()
    {
        var old = new int[2000];
        var now = new int[2000];
        for (int i = 0; i < old.Length; i++) (old[i], now[i]) = (i, 10000 + i);
        return Diffed(old, [now]);
    }

    private static Step Diffed(int[] old, int[][] versions)
    {
        var o = new ArrayBufferWriter<byte>(1 << 16);
        return frame =>
        {
            o.ResetWrittenCount();
            foreach (var h in LineDiff.Diff(old, versions[frame % versions.Length]))
            {
                Put(o, h.OldStart);
                Put(o, h.OldCount);
                Put(o, h.NewStart);
                Put(o, h.NewCount);
            }
            return o.WrittenSpan;
        };
    }

    private static readonly string[] CsLines =
    [
        "namespace Demo;", "", "/// <summary>Counts the frames.</summary>", "public sealed class Counter<T> where T : struct",
        "{", "    private readonly Dictionary<string, List<T>> _seen = [];", "    public int Count { get; private set; }",
        "    var total = count + 0x1F + 2.5e-3; // TODO: see https://example.com/x",
        "    if (total is > 3 and < 10) return $\"{total,4:N2} of {Count}\";", "    /* a block", "       over lines */",
        "    foreach (var item in _seen.Values) Console.WriteLine(@\"C:\\path\" + 'x');", "}",
    ];

    private static readonly string[] RustLines =
    [
        "use std::fmt;", "", "/// Counts the frames.", "#[derive(Clone, Debug)]", "pub struct Counter<'a> {",
        "    seen: HashMap<&'a str, Vec<u32>>,", "}", "impl<'a> Counter<'a> {",
        "    pub fn count(&self) -> usize { self.seen.len() } // TODO: cache",
        "    let total = 0x1F_u32 + 2.5e-3 as u32; println!(\"{total:>4} of {}\", self.count());",
        "    /* a block", "       over lines */", "    match x { Some(v) if v > 0 => r#\"raw \"text\"\"#, _ => b'x' }", "}",
    ];

    private static readonly string[] MarkdownLines =
    [
        "# A title", "", "Some *emphasis*, **strong**, `code` and a [link](https://example.com).", "- an item",
        "1. first", "> quoted ~~gone~~", "```rust", "fn main() { let x = 1; }", "```", "| a | b |", "|---|---|", "---",
        "Plain words that go on for a while without any mark in them at all.",
    ];

    private static Step SyntaxFile(string name, string[] from)
    {
        var doc = Made(400, from, 1, "", 14);
        var language = Syntax.ForName(name)!;
        var o = new ArrayBufferWriter<byte>(1 << 16);
        return _ =>
        {
            o.ResetWrittenCount();
            var lines = new SyntaxLines(language, i => doc[i], doc.Length);
            lines.Ensure(doc.Length);
            for (int i = 0; i < doc.Length; i++) Tokens(o, lines[i]);
            return o.WrittenSpan;
        };
    }

    private static void Tokens(ArrayBufferWriter<byte> o, IReadOnlyList<Token> tokens)
    {
        for (int i = 0; i < tokens.Count; i++)
        {
            Put(o, tokens[i].Start);
            Put(o, tokens[i].Length);
            Put(o, (int)tokens[i].Kind);
        }
    }

    private static Step SyntaxEdit(string one, string other)
    {
        var doc = Made(3000, CsLines, 1, "", 15);
        const int At = 1000;
        var lines = new SyntaxLines(Syntax.ForName("cs")!, i => doc[i], doc.Length);
        lines.Ensure(At + 60);
        var o = new ArrayBufferWriter<byte>(1 << 16);
        return frame =>
        {
            o.ResetWrittenCount();
            doc[At] = frame % 2 == 0 ? one : other;
            lines.Edit(At, 0, 0);
            lines.Ensure(At + 60);
            for (int i = At; i < At + 60; i++) Tokens(o, lines[i]);
            return o.WrittenSpan;
        };
    }

    private static Step NearMisses()
    {
        static string Long(string part) => new StringBuilder().Insert(0, part, 1900 / part.Length).ToString();
        (SyntaxLanguage, string)[] lines =
        [
            (Syntax.ForName("markdown")!, Long("*a _b ~c [d](e <f http:/ h:// ")),
            (Syntax.ForName("cs")!, Long("a/ b< TOD0 http:/ x. 1. 0x ' @ $ # ")),
            (Syntax.ForName("shell")!, Long("$ a- b= << 'c' ${d} # ")),
            (Syntax.ForName("xml")!, Long("< a= &amp b/ > <! - ")),
            (Syntax.ForName("yaml")!, Long("a b c d e f g h ")),
        ];
        var tokens = new List<Token>(4096);
        var o = new ArrayBufferWriter<byte>(1 << 18);
        return _ =>
        {
            o.ResetWrittenCount();
            foreach (var (language, line) in lines)
            {
                int block = Syntax.Start;
                Syntax.Tokenize(line, 0, language, ref block, tokens);
                Tokens(o, tokens);
                Put(o, block);
            }
            return o.WrittenSpan;
        };
    }

    private static string MarkdownText()
    {
        string[] from =
        [
            "# A title", "## A smaller one", "", "Some *emphasis*, **strong**, `code` and a [link](https://example.com) in a paragraph",
            "that goes on over more lines than one, with räksmörgås and 终端 in it.", "- an item with **bold** words",
            "  - a nested one", "1. first", "> quoted ~~gone~~ words", "```rust", "fn main() { let x = 1; /* c */ }", "```",
            "| name | what it is |", "|:-----|----------:|", "| a | the first letter |", "---", "",
        ];
        return string.Join('\n', Made(200, from, 1, "", 16));
    }

    private static Step MarkdownLayoutScene()
    {
        string text = MarkdownText();
        var o = new ArrayBufferWriter<byte>(1 << 16);
        return frame =>
        {
            o.ResetWrittenCount();
            var layout = Markdown.Parse(text).Layout(40 + frame % 50);
            foreach (var line in layout.Lines)
            {
                Put(o, line.Width);
                foreach (var piece in line.Pieces) Put(o, piece.Text);
            }
            return o.WrittenSpan;
        };
    }

    private static Step MarkdownScroll()
    {
        var layout = Markdown.Parse(MarkdownText()).Layout(200);
        var screen = new BenchRender.Screen(200, 60);
        var theme = Theme.Night;
        return frame =>
        {
            screen.Back.Clear();
            layout.Paint(screen.Back, new RenderClip(0, 0, 200, 60), 0, 0, frame % (layout.Lines.Count - 60), 60, theme);
            return screen.Render();
        };
    }

    private static Step Wrap(string[] words, bool fits)
    {
        var paragraphs = Made(50, words, fits ? 12 : 60, " ", 17);
        var o = new ArrayBufferWriter<byte>(1 << 17);
        return frame =>
        {
            o.ResetWrittenCount();
            // the C# counts each emoji of a joined one, so those paragraphs have room to spare
            int width = (fits ? 200 : 20) + frame % 60;
            foreach (var paragraph in paragraphs)
                foreach (var line in TextWrap.Wrap(paragraph, width))
                    Put(o, line.Span);
            return o.WrittenSpan;
        };
    }

    private static Step Ellipsize(string[] words)
    {
        var texts = Made(200, words, 14, " ", 18);
        var o = new ArrayBufferWriter<byte>(1 << 17);
        return frame =>
        {
            o.ResetWrittenCount();
            for (int i = 0; i < texts.Length; i++)
            {
                int width = 4 + (frame + i) % 60;
                Put(o, Text.Ellipsize(texts[i], width));
                Put(o, Text.Fit(texts[i], width, i % 2 == 0));
            }
            return o.WrittenSpan;
        };
    }
}
