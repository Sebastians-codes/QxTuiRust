using System.Globalization;
using System.Text;
using QxTui.Animation;
using QxTui.Core;
using QxTui.Reactive;

namespace Oracle;

/// <summary>Time: the scheduler, gliding sizes, signals and the sampler.</summary>
public static class Anims
{
    private static string Bits(float v) =>
        float.IsNaN(v) ? "nan" : BitConverter.SingleToInt32Bits(v).ToString(CultureInfo.InvariantCulture);

    private static string Bits(double v) =>
        double.IsNaN(v) ? "nan" : BitConverter.DoubleToInt64Bits(v).ToString(CultureInfo.InvariantCulture);

    private static long Long(Line l) => long.Parse(l.Text(), CultureInfo.InvariantCulture);
    private static double Double(Line l) => double.Parse(l.Text(), CultureInfo.InvariantCulture);

    public static void Run(Script script, Reply reply)
    {
        var clock = new VirtualTimeSource();
        var scheduler = new AnimationScheduler(clock);
        var handles = new List<IAnimationHandle>();
        // what a write of a tag does besides being noted, once
        var reactions = new Dictionary<int, Action>();
        var log = new StringBuilder();
        var eased = new Eased();
        var signal = new Signal<float>(0f);
        var subs = new List<IDisposable>();
        SmoothedSampler? sampler = null;
        double source = 0;
        int samples = 0;

        void React(int tag)
        {
            if (reactions.Remove(tag, out var act)) act();
        }

        void Animate(int tag, float from, float to, Transition t) =>
            handles.Add(scheduler.Animate(from, to, t, v =>
            {
                log.Append($"{tag}:v{Bits(v)} ");
                React(tag);
            }));

        static Transition Read(Line l) => new(
            TimeSpan.FromTicks(Long(l)), (Easing)l.Int(), (RepeatMode)l.Int(), TimeSpan.FromTicks(Long(l)));

        foreach (var l in script.Lines)
        {
            switch (l.Verb)
            {
                case "adv": clock.Advance(TimeSpan.FromTicks(Long(l))); break;
                case "anim": Animate(l.Int(), l.Float(), l.Float(), Read(l)); break;
                case "every":
                {
                    int tag = l.Int();
                    handles.Add(scheduler.Every(TimeSpan.FromTicks(Long(l)), c =>
                    {
                        log.Append($"{tag}:c{c} ");
                        React(tag);
                    }));
                    break;
                }
                case "cancel": handles[l.Int()].Dispose(); break;
                case "on-cancel":
                {
                    int tag = l.Int(), which = l.Int();
                    reactions[tag] = () => handles[which].Dispose();
                    break;
                }
                case "on-anim":
                {
                    int tag = l.Int(), next = l.Int();
                    float from = l.Float(), to = l.Float();
                    var t = Read(l);
                    reactions[tag] = () => Animate(next, from, to, t);
                    break;
                }
                case "tick":
                {
                    log.Clear();
                    int writes = scheduler.Tick();
                    reply.Add($"{log}= {writes}");
                    break;
                }
                case "state":
                    reply.Add($"{scheduler.ActiveCount} {scheduler.HasContinuousActive} "
                        + $"{scheduler.NextDiscreteDeadline()?.Ticks ?? -1} "
                        + string.Concat(handles.Select(h => h.IsCompleted ? '1' : '0')));
                    break;
                case "ease": reply.Add(Bits(Ease.Apply((Easing)l.Int(), l.Float()))); break;
                case "follow":
                {
                    int target = l.Int();
                    bool shown = l.Bool();
                    // the port stops a glide it snaps over: the C# lets it write on
                    if (!shown) eased.Reset();
                    int now = eased.Follow(target, shown ? scheduler : null, () => log.Append("e "));
                    reply.Add($"{now} {eased.Target}");
                    break;
                }
                case "reset": eased.Reset(); break;
                case "sub":
                {
                    int k = subs.Count;
                    subs.Add(signal.Subscribe(v => log.Append($"{k}:{Bits(v)} ")));
                    break;
                }
                case "unsub": subs[l.Int()].Dispose(); break;
                case "set":
                {
                    log.Clear();
                    signal.Set(l.Float());
                    reply.Add($"{log}= {signal.Version} {Bits(signal.Value)}");
                    break;
                }
                case "sampler":
                {
                    double interval = Double(l), alpha = Double(l);
                    sampler = new SmoothedSampler(() => { samples++; return source; }, interval, alpha);
                    break;
                }
                case "update":
                {
                    long now = Long(l);
                    source = Double(l);
                    bool sampled = sampler!.Update(now);
                    reply.Add($"{sampled} {samples} {Bits(sampler.Current)} {Bits(sampler.Value)} {Bits(sampler.Phase)}");
                    break;
                }
                default: throw new InvalidOperationException(l.Verb);
            }
        }
    }
}
