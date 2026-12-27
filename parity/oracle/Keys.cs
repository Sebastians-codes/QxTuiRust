using System.Globalization;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Text;
using QxTui.Terminal;

namespace Oracle;

internal static class Keys
{
    // the parser reads the machine's clock: the script's time is put in through this
    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_escSince")]
    private static extern ref long EscSince(KeyParser parser);

    // Where the port differs on purpose (parity/DIVERGENCES.md): the C# never leaves a DCS or
    // APC string on an ESC that doesn't end it, and no lone Esc gets out of a string. Both are
    // had by moving the parser into the state whose own C# code does that. The private enum:
    // Ground, Esc, Csi, Ss3, Dcs, DcsEsc, Paste, Osc, OscEsc
    private const int Esc = 1, DcsEsc = 5, OscEsc = 8;
    private static readonly FieldInfo StateField =
        typeof(KeyParser).GetField("_state", BindingFlags.NonPublic | BindingFlags.Instance)!;

    private static int StateOf(KeyParser p) => Convert.ToInt32(StateField.GetValue(p), CultureInfo.InvariantCulture);
    private static void Enter(KeyParser p, int state) =>
        StateField.SetValue(p, Enum.ToObject(StateField.FieldType, state));
    private static bool InString(KeyParser p) => StateOf(p) is DcsEsc or OscEsc;
    private static bool Pending(KeyParser p) => p.HasPending || InString(p);

    public static void Run(Script s, Reply r)
    {
        var p = new KeyParser();
        long since = 0; // the script's time of the pending Esc
        foreach (var l in s.Lines)
            switch (l.Verb)
            {
                case "new":
                    p = new KeyParser { EscAsAlt = l.Bool() };
                    break;
                case "feed":
                    var bytes = Convert.FromHexString(l.Text());
                    long now = l.Int();
                    foreach (byte b in bytes)
                    {
                        if (StateOf(p) == DcsEsc && b is not ((byte)'\\' or 0x18 or 0x1a)) Enter(p, OscEsc);
                        EscSince(p) = long.MinValue;
                        p.Feed(b);
                        if (EscSince(p) != long.MinValue || (b == 0x1b && InString(p))) since = now;
                    }
                    break;
                case "flush":
                    // far from the edge on either side, so the real clock can't tip it
                    bool settled = l.Int() - since >= KeyParser.EscSettleMs;
                    if (settled && InString(p)) Enter(p, Esc);
                    EscSince(p) = Environment.TickCount64 + (settled ? -1_000_000 : 1_000_000);
                    p.Flush();
                    break;
                case "askeys": p.FeedAsKeys(l.Text()); break;
                case "forget": p.ForgetProbes(); break;
                case "keys": r.Add(DrainKeys(p)); break;
                case "mouse": r.Add(DrainMouse(p, l.Int())); break;
                case "paste": r.Add(p.TryReadPaste(out var text) ? $"+{text}" : "-"); break;
                case "focus":
                    bool came = p.ConsumeFocusChange(out bool focused);
                    r.Add($"{came} {focused} {p.ConsumeFocusLost()}");
                    break;
                case "state": r.Add(State(p)); break;
                default: throw new ArgumentException(l.Verb);
            }
    }

    private static string DrainKeys(KeyParser p)
    {
        var out_ = new StringBuilder().Append(CultureInfo.InvariantCulture, $"{p.HasKeys} {Pending(p)}:");
        var keys = new List<KeyEvent>();
        while (p.TryReadKey(out var k)) keys.Add(k);
        for (int i = 0; i < keys.Count; i++)
        {
            var k = keys[i];
            int ch = k.Char;
            // the port's key holds a whole character: a pair that belongs together is one
            if (i + 1 < keys.Count && char.IsHighSurrogate(k.Char) && char.IsLowSurrogate(keys[i + 1].Char)
                && keys[i + 1] == k with { Char = keys[i + 1].Char } && k.Key == Key.Char)
                ch = char.ConvertToUtf32(k.Char, keys[++i].Char);
            out_.Append(CultureInfo.InvariantCulture,
                $" {(int)k.Key},{ch},{k.Shift},{k.Ctrl},{k.Alt},{(int)k.Kind},{(int)k.Base}");
        }
        return out_.ToString();
    }

    private static string DrainMouse(KeyParser p, int most)
    {
        var out_ = new StringBuilder();
        for (int i = 0; i < most && p.TryReadMouse(out var m); i++)
            out_.Append(CultureInfo.InvariantCulture,
                $" {m.X},{m.Y},{m.Button},{(int)m.Kind},{m.Px},{m.Py},{m.Shift},{m.Ctrl},{m.Alt}");
        return out_.ToString();
    }

    private static string State(KeyParser p) => string.Create(CultureInfo.InvariantCulture,
        $"fg {p.ForegroundColor} bg {p.BackgroundColor} palette {string.Join(',', p.Palette)} version {p.ColorVersion} " +
        $"flags {p.KeyboardFlags} name {p.TerminalName} da {p.DeviceAttributesSeen} graphics {p.KittyGraphicsReply} " +
        $"cell {p.CellPixW}x{p.CellPixH} window {p.WinPixW}x{p.WinPixH} pixel {p.PixelMouseSupported} " +
        $"focus {p.FocusReportsSupported} pending {Pending(p)}");
}
