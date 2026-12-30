using System.Runtime.CompilerServices;
using System.Text;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Terminal;
using QxTui.Widgets;

namespace Oracle;

/// <summary>The editing of a text field, driven as its widget is: keys, pointer and the
/// calls an app makes, and after each what the field holds.</summary>
internal static class LineEdits
{
    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_viewCol")]
    private static extern ref int ViewCol(TextField field);
    [UnsafeAccessor(UnsafeAccessorKind.Method, Name = "Width")]
    private static extern int Columns(TextField field, int from, int to);
    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_top")]
    private static extern ref int Top(TextField field);
    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_typingRun")]
    private static extern ref bool TypingRun(TextField field);
    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_dragging")]
    private static extern ref bool Dragging(TextField field);

    /// <summary>Where the port differs on purpose (parity/DIVERGENCES.md): a field of one row
    /// that is about to paint at <paramref name="width"/> columns is scrolled no further than
    /// its text's end and a cell for the cursor.</summary>
    public static void HoldScroll(TextField field, int width)
    {
        if (field.Multiline) return;
        int most = Math.Max(0, Columns(field, 0, field.Text.Length) + 1 - Math.Max(1, width - 2));
        ViewCol(field) = Math.Min(ViewCol(field), most);
    }

    public static void Run(Script script, Reply reply)
    {
        Desk? desk = null;
        TextField field = new();
        int changed = 0;
        var log = new StringBuilder();
        foreach (var l in script.Lines)
        {
            log.Clear();
            switch (l.Verb)
            {
                case "new":
                {
                    bool multiline = l.Bool(), newline = l.Bool(), masked = l.Bool();
                    int width = l.Int(), height = l.Int();
                    field = new TextField(l.Text())
                    {
                        Multiline = multiline,
                        NewlineOnShiftEnter = newline,
                        Mask = masked ? '•' : null,
                        KeepFocusOnSubmit = true,
                    };
                    changed = 0;
                    field.Changed += _ => changed++;
                    field.Submitted += _ => log.Append("submit ");
                    desk?.Dispose();
                    desk = new Desk(width, height, UI.Column(0, field.Height(height)));
                    desk.App.Focus(field);
                    desk.App.RunFrame();
                    break;
                }
                case "key":
                {
                    var key = (Key)l.Int();
                    int c = l.Int();
                    bool shift = l.Bool(), ctrl = l.Bool(), alt = l.Bool();
                    bool used = false;
                    // a character past the plane reaches the field as its two halves, one
                    // change of the text to the port
                    int before = changed;
                    bool selected = field.HasSelection;
                    foreach (char unit in c > 0xffff ? char.ConvertFromUtf32(c) : ((char)c).ToString())
                    {
                        used = field.HandleKey(new KeyEvent(key, unit, shift, Ctrl: ctrl, Alt: alt));
                        // Where the port differs on purpose (parity/DIVERGENCES.md): over a
                        // selection the C# makes two undo steps of the two halves
                        if (c > 0xffff && selected && !ctrl)
                            TypingRun(field) = char.IsHighSurrogate(unit);
                    }
                    changed = Math.Min(changed, before + 1);
                    log.Append(used ? "used " : "passed ");
                    break;
                }
                case "clip": desk!.Clipboard = l.Text(); break;
                case "insert": field.InsertText(l.Text()); break;
                case "set": field.SetText(l.Text()); break;
                case "select": field.Select(l.Int(), l.Int()); break;
                case "unselect": field.ClearSelection(); break;
                case "all": log.Append(field.SelectAll() ? "used " : "passed "); break;
                case "undo": field.Undo(); break;
                case "redo": field.Redo(); break;
                case "press":
                {
                    int x = l.Int(), y = l.Int();
                    field.OnMouse(new MouseEvent(x, y, 0, MouseKind.Press, Shift: l.Bool()));
                    break;
                }
                case "drag":
                    Dragging(field) = true;
                    field.OnMouse(new MouseEvent(l.Int(), l.Int(), 0, MouseKind.Motion));
                    break;
                case "double": field.OnDoubleClick(new Point(l.Int(), l.Int())); break;
                case "paint":
                    int columns = l.Int();
                    if (columns != desk!.Terminal.Width) desk.Terminal.Resize(columns, desk.Terminal.Height);
                    HoldScroll(field, columns);
                    field.Invalidate();
                    desk.App.RunFrame();
                    log.Append($"view {ViewCol(field)} top {Top(field)} rows {field.RowsFor(desk.Terminal.Width)} ");
                    break;
                default: throw new InvalidOperationException(l.Verb);
            }
            var (start, length) = field.Selection;
            log.Append($"cursor {field.Cursor} sel {start} {length} changed {changed}");
            foreach (var copy in desk!.Copied) log.Append(" copied ").Append(copy);
            desk.Copied.Clear();
            reply.Add(log.ToString());
            reply.Add(field.Text);
        }
        desk?.Dispose();
    }
}
