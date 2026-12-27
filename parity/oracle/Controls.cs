using System.Runtime.CompilerServices;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Render;
using QxTui.Terminal;

namespace Oracle;

/// <summary>A widget that says what it hears, for the input steps of <see cref="Screens"/>. The
/// same in crates/parity/tests/screen/controls.rs.</summary>
internal sealed class Control(int id, Action<string> say, Func<Widget, int> number) : Widget
{
    public const int Focus = 1, Click = 2, Captures = 4, RightButton = 8, Keys = 16, Mouse = 32,
        Source = 64, Takes = 128, Selects = 256;

    public readonly int Number = id;
    private int _bits, _used;
    private Point? _from;

    public void Set(int bits)
    {
        _bits = bits;
        Focusable = (bits & Focus) != 0;
        Clickable = (bits & Click) != 0;
        CapturesMouse = (bits & Captures) != 0;
        TakesRightButton = (bits & RightButton) != 0;
    }

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_dragGhost")]
    private static extern ref DragGhost? Ghost(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_needsLayout")]
    private static extern ref bool NeedsLayout(App app);

    public static string Told(KeyEvent k) =>
        $"{(int)k.Key},{(int)k.Char},{B(k.Shift)},{B(k.Ctrl)},{B(k.Alt)},{(int)k.Kind}";

    public static string Told(MouseEvent m) =>
        $"{m.X},{m.Y},{m.Button},{(int)m.Kind},{B(m.Shift)},{B(m.Ctrl)},{B(m.Alt)}";

    private static int B(bool b) => b ? 1 : 0;

    public override void Render(CellBuffer buffer)
    {
        var r = Rect;
        buffer.FillRect(r.X, r.Y, r.W, r.H, new Cell { Char = ' ', Fg = -1, Bg = -1 });
        string state = $"{Number}{(Hovered ? 'h' : '-')}{(Pressed ? 'p' : '-')}{(Focused ? 'f' : '-')}{_used % 10}";
        buffer.WriteTextClipped(Clip, r.X, r.Y, state, fg: -1, bg: -1);
    }

    private bool Use(int bit)
    {
        if ((_bits & bit) == 0) return false;
        _used++;
        Invalidate();
        return true;
    }

    public override bool HandleKey(KeyEvent ev)
    {
        say($"key {Number} {Told(ev)}");
        return Use(Keys);
    }

    public override bool HandleKeyRelease(KeyEvent ev)
    {
        say($"release {Number} {Told(ev)}");
        return Use(Keys);
    }

    public override bool SelectAll()
    {
        say($"select {Number}");
        return Use(Selects);
    }

    public override void OnDescendantFocused(Widget focused) =>
        say($"within {Number} {number(focused)}");

    public override bool OnMouse(MouseEvent ev)
    {
        say($"mouse {Number} {Told(ev)}");
        var at = new Point(ev.X, ev.Y);
        if (ev.Kind == MouseKind.Press) _from = at;
        else if (ev.Kind == MouseKind.Release) _from = null;
        else if (ev.Kind == MouseKind.Motion && (_bits & Source) != 0 && _from is { } from && from != at)
        {
            _from = null;
            Invalidate();
            var app = App!;
            bool laidOut = !NeedsLayout(app);
            if (app.BeginDrag(this, new DragData(Number, "d"), ev.X, ev.Y) is { } session) Follow(session);
            // the ghost is not ported yet
            if (Ghost(app) is { } ghost)
            {
                Ghost(app) = null;
                app.PopOverlay(ghost);
            }
            // nor may its coming and going lay the screen out again
            if (laidOut) NeedsLayout(app) = false;
            return true;
        }
        return Use(Mouse);
    }

    public override void OnClick(Point local) => say($"click {Number} {local.X},{local.Y}");

    public override void OnDoubleClick(Point local) => say($"double {Number} {local.X},{local.Y}");

    public override DropEffect DragOver(DragSession session, Point local)
    {
        say($"over {Number} {local.X},{local.Y} {B(session.Ctrl)}");
        if ((_bits & Takes) == 0) return DropEffect.None;
        return session.Ctrl ? DropEffect.Copy : DropEffect.Move;
    }

    public override void DragLeave(DragSession session) => say($"leave {Number}");

    public override void Drop(DragSession session, Point local, DropEffect effect) =>
        say($"drop {Number} {session.Payload} {local.X},{local.Y} {(int)effect}");

    /// <summary>The port tells a source through its own methods what the original tells the
    /// session.</summary>
    private void Follow(DragSession session)
    {
        // the session goes on telling a widget that is gone; the port has none left to tell
        session.Moved += s => { if (!_gone) say($"moved {Number} {s.X},{s.Y}"); };
        session.Ended += (_, effect) => { if (!_gone) say($"ended {Number} {(int)effect}"); };
    }

    private bool _gone;

    public override void Dispose()
    {
        _gone = true;
        base.Dispose();
    }
}
