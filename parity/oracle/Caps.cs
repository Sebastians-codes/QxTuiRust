using QxTui.Terminal;

namespace Oracle;

internal static class Caps
{
    public static void Run(Script s, Reply r)
    {
        var sniffer = new CprSniffer();
        var pass = new List<byte>();
        foreach (var l in s.Lines)
            switch (l.Verb)
            {
                case "safe":
                    var name = Opt(l);
                    r.Add($"{TerminalCaps.BackgroundEraseSafe(name)} {TerminalCaps.RepSafe(name)} {TerminalCaps.HardwareScrollSafe(name)}");
                    break;
                case "graphics": r.Add($"{TerminalCaps.KittyGraphics(Opt(l), Opt(l), Opt(l))}"); break;
                case "band": r.Add($"{(int)TerminalCaps.InlineBandOverflow(Opt(l), Opt(l), Opt(l))}"); break;
                case "sequences":
                    r.Add(TerminalSequences.Enter);
                    r.Add(TerminalSequences.Exit);
                    r.Add(TerminalSequences.ExitModes);
                    break;
                case "sniffer":
                    sniffer = new CprSniffer { PassKeyShapes = l.Bool() };
                    pass.Clear();
                    break;
                case "sniff":
                    foreach (byte b in Convert.FromHexString(l.Text())) sniffer.Feed(b, pass);
                    Report();
                    break;
                case "giveup":
                    sniffer.FlushPending(pass);
                    Report();
                    break;
                default: throw new ArgumentException(l.Verb);
            }

        void Report()
        {
            r.Add($"{sniffer.Result?.Row},{sniffer.Result?.Col} {Convert.ToHexString(pass.ToArray())}");
            pass.Clear();
        }
    }

    // a text that may be missing: "0", or "1" and the text
    private static string? Opt(Line l) => l.Bool() ? l.Text() : null;
}
