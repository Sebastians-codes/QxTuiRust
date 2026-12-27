using System.Buffers;
using System.Buffers.Binary;

namespace Oracle;

/// <summary>What a benchmark scene leaves behind, written without allocating.</summary>
internal static class Out
{
    public static void Byte(ArrayBufferWriter<byte> to, int v)
    {
        to.GetSpan(1)[0] = (byte)v;
        to.Advance(1);
    }

    public static void Short(ArrayBufferWriter<byte> to, int v)
    {
        BinaryPrimitives.WriteUInt16LittleEndian(to.GetSpan(2), (ushort)v);
        to.Advance(2);
    }

    public static void Int(ArrayBufferWriter<byte> to, int v)
    {
        BinaryPrimitives.WriteInt32LittleEndian(to.GetSpan(4), v);
        to.Advance(4);
    }
}
