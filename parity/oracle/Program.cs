// The oracle: the original C# QxTui, answering the scripts the Rust port runs too.
//   (no arguments)      requests on stdin, replies on stdout, until stdin closes
//   bench <name> ...    times a benchmark scene (see Bench.cs)
//
// A request is a length (u32, little endian) and that many bytes of UTF-8: the module's name on
// the first line, then the script. A reply is a count of parts, then each part as length and
// bytes. A script that throws answers with one part: "error: " and the exception's type.
using System.Buffers.Binary;
using System.Text;
using Oracle;

var modules = new Dictionary<string, Action<Script, Reply>>
{
    // one line per module, each in a file of its own (parity/oracle/<Name>.cs)
    ["color"] = Basics.Color,
    ["width"] = Basics.Width,
    ["buffer"] = Buffers.Run,
    ["keys"] = Keys.Run,
    ["caps"] = Caps.Run,
    ["layout"] = Layouts.Run,
    ["anim"] = Anims.Run,
    ["theme"] = Themes.Run,
    ["chars"] = Chars.Run,
    ["fuzzy"] = Fuzz.Run,
    ["diff"] = LineDiffs.Run,
    ["syntax"] = Syntaxes.Run,
    ["text"] = Texts.Run,
    ["markdown"] = Markdowns.Run,
    ["render"] = Renders.Run,
    ["cores"] = Renders.Cores,
    ["painters"] = Painters.Run,
    ["stream"] = Terminals.Stream,
    ["presenter"] = Terminals.Presenter,
    ["pacer"] = Terminals.Pacer,
    ["lineedit"] = LineEdits.Run,
    ["screen"] = Screens.Run,
    ["canvas"] = Canvases.Run,
    ["ui"] = Uis.Run,
    ["spinner"] = Spinners.Run,
    ["clipboard"] = Clipboards.Run,
    ["scheduler"] = Schedulers.Run,
};

if (args.Length > 0 && args[0] == "bench") return Bench.Run(args[1..]);

using var input = Console.OpenStandardInput();
using var output = new BufferedStream(Console.OpenStandardOutput(), 1 << 16);
var head = new byte[4];
while (input.ReadAtLeast(head, 4, throwOnEndOfStream: false) == 4)
{
    var body = new byte[BinaryPrimitives.ReadUInt32LittleEndian(head)];
    input.ReadExactly(body);
    var script = new Script(Encoding.UTF8.GetString(body));
    var reply = new Reply();
    try { modules[script.Module](script, reply); }
    catch (Exception e)
    {
        Console.Error.WriteLine($"oracle: {script.Module}: {e}");
        reply = new Reply();
        reply.Add($"error: {e.GetType().Name}");
    }
    reply.WriteTo(output);
    output.Flush();
}
return 0;
