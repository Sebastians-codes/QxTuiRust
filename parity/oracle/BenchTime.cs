using System.Buffers;
using QxTui.Animation;
using QxTui.Reactive;

namespace Oracle;

/// <summary>Animations and signals: thousands of running values, timers none of which is due,
/// and values set. The same in crates/parity/src/bench/time.rs.</summary>
internal static class BenchTime
{
    public static Dictionary<string, Func<Step>> Scenes() => new()
    {
        ["anim-running"] = Running,
        ["anim-quiet"] = Quiet,
        ["signals"] = Signals,
    };

    private static Step Running()
    {
        var clock = new VirtualTimeSource();
        var scheduler = new AnimationScheduler(clock);
        var values = new float[5000];
        for (int i = 0; i < values.Length; i++)
        {
            int at = i;
            var transition = new Transition(TimeSpan.FromMilliseconds(200 + i * 7 % 1000), (Easing)(i % 7),
                i % 2 == 0 ? RepeatMode.Loop : RepeatMode.Reverse, TimeSpan.FromMilliseconds(i % 50));
            scheduler.Animate(i % 100, 1000f, transition, v => values[at] = v);
        }
        return Ticking(clock, scheduler, values);
    }

    private static Step Quiet()
    {
        var clock = new VirtualTimeSource();
        var scheduler = new AnimationScheduler(clock);
        for (int i = 0; i < 5000; i++) scheduler.Every(TimeSpan.FromSeconds(3600 + i), _ => { });
        return Ticking(clock, scheduler, []);
    }

    private static Step Ticking(VirtualTimeSource clock, AnimationScheduler scheduler, float[] values)
    {
        int writes = 0, next = 0;
        var written = new ArrayBufferWriter<byte>(1 << 20);
        Bench.Shown = _ =>
        {
            written.ResetWrittenCount();
            Out.Int(written, writes);
            Out.Int(written, next);
            foreach (float v in values) Out.Int(written, BitConverter.SingleToInt32Bits(v));
            return written.WrittenSpan;
        };
        var frame = TimeSpan.FromMilliseconds(16);
        return _ =>
        {
            clock.Advance(frame);
            writes = scheduler.Tick();
            next = scheduler.HasContinuousActive
                ? -1
                : scheduler.NextDiscreteDeadline() is { } d ? (int)(long)d.TotalMilliseconds : -2;
            return default;
        };
    }

    private static Step Signals()
    {
        long told = 0;
        var signals = new Signal<int>[2000];
        for (int i = 0; i < signals.Length; i++)
        {
            signals[i] = new Signal<int>(0);
            signals[i].Subscribe(v => told += v);
        }
        var written = new ArrayBufferWriter<byte>(1 << 20);
        Bench.Shown = _ =>
        {
            written.ResetWrittenCount();
            Out.Int(written, (int)told);
            foreach (var s in signals)
            {
                Out.Int(written, s.Value);
                Out.Int(written, (int)s.Version);
            }
            return written.WrittenSpan;
        };
        return frame =>
        {
            for (int i = 0; i < signals.Length; i++)
                signals[i].Set(i % 2 == 0 ? frame % 1000 + i : i);
            return default;
        };
    }
}
