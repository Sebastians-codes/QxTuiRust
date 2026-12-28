using System.Globalization;
using System.Text;
using QxTui.Render;
using QxTui.Terminal;

namespace Oracle;

/// <summary>The terminal side: the stream terminal, the writer thread and the frame pacer.</summary>
internal static class Terminals
{
    private sealed class Output : System.IO.Stream
    {
        public readonly List<byte> Bytes = [];
        public bool Fails;

        public override void Write(ReadOnlySpan<byte> buffer)
        {
            if (Fails) throw new IOException("gone");
            foreach (byte b in buffer) Bytes.Add(b);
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

    public static void Stream(Script s, Reply r)
    {
        StreamTerminal term = null!;
        Output output = null!;
        int closed = 0;
        foreach (var l in s.Lines)
            switch (l.Verb)
            {
                case "new":
                    output = new Output();
                    closed = 0;
                    term = new StreamTerminal(new MemoryStream(), output, l.Int(), l.Int());
                    term.Closed += () => closed++;
                    break;
                case "enter": term.Enter(); break;
                case "exit": term.Exit(l.Bool()); break;
                case "write": term.Write(Encoding.UTF8.GetBytes(l.Text())); break;
                case "resize": term.Resize(l.Int(), l.Int()); break;
                case "identity": term.SetIdentity(l.Text(), l.Text(), l.Text(), l.Int(), l.Int()); break;
                case "fail": output.Fails = true; break;
                case "consume": r.Add($"{term.ConsumeResize()}"); break;
                case "state":
                    r.Add($"{term.Width} {term.Height} {term.ResizePending} {term.InputClosed} {term.OutputClosed} {closed}");
                    r.Add($"{term.Term}|{term.TermProgram}|{term.ColorTerm}|{term.CellPixelWidth}|{term.CellPixelHeight}");
                    r.Add(output.Bytes.ToArray());
                    break;
                default: throw new ArgumentException(l.Verb);
            }
    }

    /// <summary>A terminal that takes nothing while the gate is shut.</summary>
    private sealed class Gate
    {
        public readonly ManualResetEventSlim Open = new(true);
        public readonly ManualResetEventSlim Entered = new(false);
        public readonly MemoryStream Bytes = new();

        public void Write(ReadOnlySpan<byte> b)
        {
            Entered.Set();
            if (!Open.Wait(TimeSpan.FromSeconds(10))) throw new TimeoutException("the gate stayed shut");
            lock (Bytes) Bytes.Write(b);
        }
    }

    /// <summary>Bytes as runs, so that a big frame makes a short reply.</summary>
    private static string Runs(ReadOnlySpan<byte> bytes)
    {
        var text = new StringBuilder();
        for (int i = 0; i < bytes.Length;)
        {
            int n = bytes[i..].IndexOfAnyExcept(bytes[i]);
            if (n < 0) n = bytes.Length - i;
            text.Append(CultureInfo.InvariantCulture, $"{bytes[i]}x{n} ");
            i += n;
        }
        return text.ToString();
    }

    public static void Presenter(Script s, Reply r)
    {
        FramePresenter? presenter = null;
        Gate gate = null!;
        foreach (var l in s.Lines)
            switch (l.Verb)
            {
                case "new":
                    presenter?.Dispose();
                    gate = new Gate();
                    presenter = new FramePresenter(gate.Write);
                    break;
                case "shut": // the writer gets stuck in the write of this
                    gate.Open.Reset();
                    gate.Entered.Reset();
                    if (l.Bool()) presenter!.Submit(Frame(l), l.Int());
                    else presenter!.SubmitControl(Encoding.UTF8.GetBytes(l.Text()));
                    if (!gate.Entered.Wait(TimeSpan.FromSeconds(10))) throw new TimeoutException("never written");
                    break;
                case "submit": presenter!.Submit(Frame(l), l.Int()); break;
                case "control": presenter!.SubmitControl(Encoding.UTF8.GetBytes(l.Text())); break;
                case "graphics": presenter!.SubmitGraphicsFrame(l.Int(), Encoding.UTF8.GetBytes(l.Text())); break;
                case "forget": presenter!.CancelGraphicsFrame(l.Int()); break;
                case "pause": presenter!.GraphicsFramesPaused = l.Bool(); break;
                case "cancel": r.Add($"{presenter!.CancelPending()}"); break;
                case "abort": presenter!.AbortInFlight(); break;
                case "ids": r.Add($"{presenter!.ClaimedId} {presenter.WrittenId} {presenter.DroppedCount}"); break;
                case "release":
                    gate.Open.Set();
                    presenter!.Drain(10_000);
                    lock (gate.Bytes)
                    {
                        r.Add(Runs(gate.Bytes.ToArray()));
                    }
                    // Drain is over once a frame's id is written, before the frame is counted. The
                    // writer takes these bytes only after it has counted it.
                    presenter.SubmitControl("."u8);
                    presenter.Drain(10_000);
                    lock (gate.Bytes) gate.Bytes.SetLength(0);
                    r.Add($"{presenter.ClaimedId} {presenter.WrittenId} {presenter.PresentedCount} {presenter.DroppedCount}");
                    break;
                default: throw new ArgumentException(l.Verb);
            }
        presenter?.Dispose();
    }

    private static byte[] Frame(Line l)
    {
        var frame = new byte[l.Int()];
        Array.Fill(frame, (byte)l.Int());
        return frame;
    }

    private static double Number(Line l) =>
        BitConverter.Int64BitsToDouble(long.Parse(l.Text(), CultureInfo.InvariantCulture));

    public static void Pacer(Script s, Reply r)
    {
        FramePacer pacer = null!;
        foreach (var l in s.Lines)
            switch (l.Verb)
            {
                // a budget so small that no frame ever waits
                case "new":
                    pacer = new FramePacer(60);
                    pacer.SetTargetFps(1e12);
                    break;
                case "rate":
                    bool taken = true;
                    try { pacer.SetTargetFps(Number(l)); }
                    catch (ArgumentOutOfRangeException) { taken = false; }
                    r.Add($"{taken} {pacer.TargetFps} {BitConverter.DoubleToInt64Bits(pacer.TargetRate)}");
                    pacer.SetTargetFps(1e12);
                    break;
                case "work":
                    while (l.More) pacer.PaceFrame(Number(l));
                    r.Add($"{pacer.FrameCount} {BitConverter.DoubleToInt64Bits(pacer.FrameTimeP50Ms)} {BitConverter.DoubleToInt64Bits(pacer.FrameTimeP99Ms)}");
                    break;
                default: throw new ArgumentException(l.Verb);
            }
    }
}
