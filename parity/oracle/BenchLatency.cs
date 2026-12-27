using System.Buffers;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using QxTui.Render;
using QxTui.Terminal;

namespace Oracle;

/// <summary>From a key's bytes arriving to its frame's bytes handed to write: a frame loop on
/// its own thread, asleep when the key comes. crates/parity/src/bench/latency.rs.
/// Two loops: "stream" reads as StreamTerminal does, through its reader thread; "tty" polls
/// the descriptor itself and reads it, as PosixTerminal does a real terminal.</summary>
internal static class BenchLatency
{
    public static Dictionary<string, Func<Step>> Scenes()
    {
        var scenes = new Dictionary<string, Func<Step>>();
        foreach (var tty in new[] { false, true })
        {
            var how = tty ? "tty" : "stream";
            scenes.Add($"latency-{how}-type", () => Of(tty, 80, 24, Typed));
            scenes.Add($"latency-{how}-page", () => Of(tty, 200, 50, Page));
        }
        return scenes;
    }

    private delegate void Paint(CellBuffer back, string[] lines, int n, int ch);

    private static readonly string[] Letters =
        Enumerable.Range(0, 26).Select(i => ((char)('a' + i)).ToString()).ToArray();

    private static void Typed(CellBuffer back, string[] lines, int n, int ch)
    {
        int at = n % (back.Width * back.Height);
        back.WriteText(at % back.Width, at / back.Width, Letters[ch - 'a']);
    }

    private static void Page(CellBuffer back, string[] lines, int n, int ch)
    {
        for (int y = 0; y < back.Height; y++) back.WriteText(0, y, lines[(n + y) % lines.Length]);
    }

    /// <summary>Where the frames end up.</summary>
    private sealed class Sink : Stream
    {
        public readonly byte[] Bytes = new byte[1 << 20];
        public int Used;
        /// <summary>An array, so that it can be read volatile: a stream's field cannot.</summary>
        public readonly int[] Frames = new int[1];

        public override void Write(ReadOnlySpan<byte> buffer)
        {
            buffer.CopyTo(Bytes.AsSpan(Used));
            Used += buffer.Length;
            Volatile.Write(ref Frames[0], Frames[0] + 1);
        }

        public override void Write(byte[] buffer, int offset, int count) => Write(buffer.AsSpan(offset, count));
        public override bool CanRead => false;
        public override bool CanWrite => true;
        public override bool CanSeek => false;
        public override long Length => throw new NotSupportedException();
        public override long Position { get => throw new NotSupportedException(); set => throw new NotSupportedException(); }
        public override void Flush() { }
        public override int Read(byte[] buffer, int offset, int count) => throw new NotSupportedException();
        public override long Seek(long offset, SeekOrigin origin) => throw new NotSupportedException();
        public override void SetLength(long value) => throw new NotSupportedException();
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct PollFd
    {
        public int Fd;
        public short Events, REvents;
    }

    [DllImport("libc")]
    private static extern int poll(ref PollFd fds, nuint nfds, int timeout);

    [DllImport("libc")]
    private static extern nint read(int fd, ref byte buffer, nuint count);

    private static void Run(bool tty, int width, int height, Paint paint, AnonymousPipeClientStream input, Sink sink)
    {
        using var wake = new AutoResetEvent(false);
        using var empty = new MemoryStream();
        var term = new StreamTerminal(tty ? empty : input, sink, width, height);
        term.SetWake(() => wake.Set());
        using var presenter = new FramePresenter(term.Write);
        var parser = new KeyParser();
        using var back = new CellBuffer(width, height);
        using var renderer = new Renderer(width, height);
        var output = new ArrayBufferWriter<byte>(1 << 16);
        var lines = Enumerable.Range(0, 64).Select(y => string.Create(width, y, static (s, y) =>
        {
            for (int x = 0; x < s.Length; x++) s[x] = (char)('a' + (x * 7 + y * 3) % 26);
        })).ToArray();
        var buffer = new byte[4096];
        int fd = (int)input.SafePipeHandle.DangerousGetHandle();
        int keys = 0;
        while (true)
        {
            if (tty)
            {
                var pfd = new PollFd { Fd = fd, Events = 1 };
                if (poll(ref pfd, 1, 1000) <= 0) continue;
                nint n = read(fd, ref buffer[0], (nuint)buffer.Length);
                if (n <= 0) return;
                for (int i = 0; i < n; i++) parser.Feed(buffer[i]);
            }
            else
            {
                wake.WaitOne(1000);
                while (term.TryReadInput(out byte b)) parser.Feed(b);
                if (term.InputClosed) return;
            }
            while (parser.TryReadKey(out var key))
            {
                paint(back, lines, keys, key.Char);
                keys++;
                output.ResetWrittenCount();
                renderer.Render(back, output);
                presenter.Submit(output.WrittenSpan, keys);
            }
        }
    }

    private static Step Of(bool tty, int width, int height, Paint paint)
    {
        var typist = new AnonymousPipeServerStream(PipeDirection.Out);
        var input = new AnonymousPipeClientStream(PipeDirection.In, typist.ClientSafePipeHandle);
        var sink = new Sink();
        new Thread(() => Run(tty, width, height, paint, input, sink)) { IsBackground = true }.Start();
        var key = new byte[1];
        var frame = new byte[1 << 20];
        // nothing to show: the pause lets every thread fall asleep before the next key
        Bench.Shown = _ =>
        {
            Thread.Sleep(1);
            return default;
        };
        return n =>
        {
            int want = Volatile.Read(ref sink.Frames[0]) + 1;
            key[0] = (byte)('a' + n % 26);
            typist.Write(key);
            // spinning, so that hearing of the frame adds no time of its own
            while (Volatile.Read(ref sink.Frames[0]) < want) Thread.SpinWait(1);
            int length = sink.Used;
            sink.Bytes.AsSpan(0, length).CopyTo(frame);
            sink.Used = 0;
            return frame.AsSpan(0, length);
        };
    }
}
