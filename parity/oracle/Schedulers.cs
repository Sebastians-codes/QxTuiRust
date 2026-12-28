using System.Text;
using QxTui.Animation;
using QxTui.Core;

namespace Oracle;

internal static class Schedulers
{
    // "new": a fresh scheduler on a clock at zero
    // "after ms tag act arg" / "every ms tag act arg" / "post tag act arg": work that writes its
    // tag down and then does `act`
    // "cancel n": the n-th timer made; "advance ms"; "run": one pass, and what it did
    public static void Run(Script s, Reply r)
    {
        VirtualTimeSource clock = null!;
        CoreScheduler scheduler = null!;
        var timers = new List<IDisposable>();
        var log = new StringBuilder();

        Action Work(string tag, string act, int arg, int self) => () =>
        {
            log.Append(tag).Append(' ');
            var span = TimeSpan.FromMilliseconds(arg);
            switch (act)
            {
                case "post": scheduler.Post(Work(tag + "p", "none", 0, -1)); break;
                case "after": Timer(false, span, tag + "a", "none", 0); break;
                case "every": Timer(true, span, tag + "e", "none", 0); break;
                case "stop": if (self >= 0) timers[self].Dispose(); break;
                case "throw": throw new InvalidOperationException();
            }
        };

        void Timer(bool every, TimeSpan span, string tag, string act, int arg)
        {
            var work = Work(tag, act, arg, timers.Count);
            timers.Add(every ? scheduler.Every(span, work) : scheduler.After(span, work));
        }

        foreach (var l in s.Lines)
        {
            switch (l.Verb)
            {
                case "new":
                    scheduler?.Dispose();
                    clock = new VirtualTimeSource();
                    scheduler = new CoreScheduler(clock);
                    scheduler.Faulted += _ => log.Append("fault ");
                    timers.Clear();
                    break;
                case "after" or "every":
                    var span = TimeSpan.FromMilliseconds(l.Int());
                    Timer(l.Verb == "every", span, l.Text(), l.Text(), l.Int());
                    break;
                case "post":
                    scheduler.Post(Work(l.Text(), l.Text(), l.Int(), -1));
                    break;
                case "cancel":
                    timers[l.Int()].Dispose();
                    break;
                case "advance":
                    clock.Advance(TimeSpan.FromMilliseconds(l.Int()));
                    break;
                case "run":
                    bool ran = scheduler.RunOnce();
                    var next = scheduler.NextDue is { } due ? ((long)due.TotalMilliseconds).ToString() : "-";
                    r.Add($"{(ran ? 1 : 0)} {log}next {next}");
                    log.Clear();
                    break;
            }
        }
        scheduler?.Dispose();
    }
}
