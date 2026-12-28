using System.Diagnostics;

namespace Oracle;

/// <summary>One benchmark scene: a step is one frame, answering the bytes it wrote.</summary>
public delegate ReadOnlySpan<byte> Step(int frame);

/// <summary>The scenes the port is timed against. Each is written the same in Rust
/// (crates/parity/src/bench/), and both sides hash what they wrote: a scene only counts when
/// the hashes agree, so neither side can win by doing less.</summary>
public static class Bench
{
    private static readonly Dictionary<string, Func<Step>> Scenes = All();

    private static Dictionary<string, Func<Step>> All()
    {
        var scenes = BenchRender.Scenes();
        foreach (var more in new[]
        {
            BenchPaint.Scenes(), BenchLayout.Scenes(), BenchTime.Scenes(),
            BenchInput.Scenes(), BenchTheme.Scenes(), BenchLatency.Scenes(), BenchWidgets.Scenes(),
            BenchEvents.Scenes(), BenchTyped.Scenes(), BenchOverlays.Scenes(), BenchLoop.Scenes(),
            BenchNotes.Scenes(), BenchBars.Scenes(),
        })
        {
            foreach (var (name, scene) in more) scenes.Add(name, scene);
        }
        BenchText.Add(scenes);
        return scenes;
    }

    /// <summary>Set by a scene whose writing out would swamp the step's own time: read after
    /// the clock has stopped, and hashed like what the step wrote.</summary>
    public static Step? Shown;

    /// <summary>Set by a scene with <see cref="LinedBlanks"/>' stand-ins in what it writes.</summary>
    public static bool StandIns;

    /// <summary>name, frames to warm up, frames to time → "p50ns p99ns meanns bytes hash allocated".</summary>
    public static int Run(string[] args)
    {
        if (args.Length == 0) { foreach (var name in Scenes.Keys) Console.WriteLine(name); return 0; }
        int warm = int.Parse(args[1]), frames = int.Parse(args[2]);
        var step = Scenes[args[0]]();
        ulong hash = 0xcbf29ce484222325;
        long bytes = 0;
        var times = new long[frames];
        for (int i = 0; i < warm; i++) step(i);
        long allocated = GC.GetTotalAllocatedBytes(true);
        for (int i = 0; i < frames; i++)
        {
            long t = Stopwatch.GetTimestamp();
            var wrote = step(warm + i);
            times[i] = Stopwatch.GetTimestamp() - t;
            if (Shown is not null)
            {
                var shown = Shown(warm + i);
                bytes += shown.Length;
                foreach (byte b in shown) hash = (hash ^ b) * 0x100000001b3;
            }
            // neither side's parking of the cursor counts: after bands the port parks and the
            // C# doesn't (parity/DIVERGENCES.md)
            var end = "\e[?2026l"u8;
            var park = "\e[1;1H"u8;
            bool synced = wrote.EndsWith(end);
            var body = synced ? wrote[..^end.Length] : wrote;
            if (body.EndsWith(park))
            {
                body = body[..^park.Length];
                bytes += body.Length + (synced ? end.Length : 0);
                foreach (byte b in body) hash = (hash ^ Drawn(b)) * 0x100000001b3;
                if (synced) foreach (byte b in end) hash = (hash ^ b) * 0x100000001b3;
                continue;
            }
            bytes += wrote.Length;
            foreach (byte b in wrote) hash = (hash ^ Drawn(b)) * 0x100000001b3;
        }
        allocated = GC.GetTotalAllocatedBytes(true) - allocated;
        double ns = 1e9 / Stopwatch.Frequency;
        double mean = times.Average() * ns;
        Array.Sort(times);
        Console.WriteLine($"{(long)(times[frames / 2] * ns)} {(long)(times[frames * 99 / 100] * ns)} {(long)mean} {bytes} {hash:x16} {allocated / frames}");
        return 0;
    }

    private static byte Drawn(byte b) => StandIns ? LinedBlanks.Shown(b) : b;

    /// <summary>The generator both sides draw from (xorshift64*).</summary>
    public struct Rng(ulong seed)
    {
        private ulong _s = seed | 1;
        public ulong Next() { _s ^= _s >> 12; _s ^= _s << 25; _s ^= _s >> 27; return _s * 0x2545F4914F6CDD1D; }
        public int Below(int n) => (int)((Next() >> 32) * (ulong)n >> 32);
    }
}
