using System.Buffers;
using QxTui.Render;

namespace Oracle;

/// <summary>A blank with a line through or under it: the C# draws the line in the colour of the
/// text before it, the port in the blank's own (parity/DIVERGENCES.md). A character the C# does
/// draw in its own colour, so one stands in for each such blank in the C#'s buffer, and becomes a
/// blank again in the bytes. Every other blank is left as it is, to be compared.</summary>
internal static class LinedBlanks
{
    // DEL: text that holds it is painted with a blank in its place, so no app has it in a cell
    private const char StandIn = '\x7f';

    private const CellStyle Underlines = CellStyle.Underline | CellStyle.DoubleUnderline | CellStyle.CurlyUnderline;

    public static void Mark(CellBuffer b) => Mark(b.Raw);

    public static void Mark(Span<Cell> cells)
    {
        foreach (ref var c in cells)
        {
            if (c.Char is not (' ' or StandIn) || c.WidePad || c.Place != 0) continue;
            bool lined = c.Strike || (c.Style & Underlines) != 0 && c.UnderlineColor == -1;
            c.Char = lined ? StandIn : ' ';
        }
    }

    /// <summary>The buffer as the app painted it; the next frame is marked anew.</summary>
    public static void Unmark(CellBuffer b)
    {
        foreach (ref var c in b.Raw)
            if (c.Char == StandIn) c.Char = ' ';
    }

    public static byte Shown(byte written) => written == StandIn ? (byte)' ' : written;

    /// <summary>What was written, blanks for their stand-ins.</summary>
    public static ReadOnlySpan<byte> Shown(ArrayBufferWriter<byte> written)
    {
        var bytes = written.WrittenSpan.ToArray();
        bytes.AsSpan().Replace((byte)StandIn, (byte)' ');
        return bytes;
    }
}
