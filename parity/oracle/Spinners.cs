using System.Text;
using QxTui.Animation;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Widgets;

namespace Oracle;

/// <summary>Spinners among labels, in rows and columns, as time passes. A frame line answers
/// with the bytes written and the screen's cells.</summary>
internal static class Spinners
{
    public static void Run(Script s, Reply r)
    {
        var term = new BenchWidgets.Sink();
        var time = new VirtualTimeSource();
        var widgets = new Dictionary<int, Widget>();
        App? app = null;
        foreach (var l in s.Lines)
        {
            switch (l.Verb)
            {
                case "new":
                {
                    term.Resize(l.Int(), l.Int());
                    term.ConsumeResize();
                    var root = new Container();
                    root.Node.Direction = FlexDirection.Column;
                    widgets[0] = root;
                    app = new App(term, root.Node, time: time, asyncPresenting: false);
                    break;
                }
                case "add":
                {
                    int id = l.Int(), parent = l.Int(), kind = l.Int(), hz = l.Int();
                    var role = (ThemeRole)l.Int();
                    var text = l.Text();
                    Widget w = kind switch
                    {
                        0 => new Spinner(hz) { Role = role },
                        1 => new Label(() => text, role),
                        _ => new Container(),
                    };
                    if (kind == 2) w.Node.Direction = FlexDirection.Row;
                    widgets[id] = w;
                    widgets[parent].AddChild(w);
                    break;
                }
                case "remove":
                {
                    var w = widgets[l.Int()];
                    w.Parent?.RemoveChild(w);
                    break;
                }
                case "detach":
                {
                    var w = widgets[l.Int()];
                    w.Parent?.RemoveChild(w, dispose: false);
                    break;
                }
                case "attach":
                {
                    var parent = widgets[l.Int()];
                    var w = widgets[l.Int()];
                    w.Parent?.RemoveChild(w, dispose: false);
                    parent.AddChild(w);
                    break;
                }
                case "collapse": widgets[l.Int()].Collapsed = l.Bool(); break;
                case "enable": widgets[l.Int()].Enabled = l.Bool(); break;
                case "resize": term.Resize(l.Int(), l.Int()); break;
                case "tick": time.Advance(TimeSpan.FromMilliseconds(l.Int())); break;
                case "frame":
                {
                    term.Written.ResetWrittenCount();
                    app!.RunFrame();
                    r.Add(term.Written.WrittenSpan.ToArray());
                    var cells = new StringBuilder();
                    for (int y = 0; y < term.Height; y++)
                        for (int x = 0; x < term.Width; x++)
                            cells.Append((int)app.Back[x, y].Char).Append(',').Append(app.Back[x, y].Fg).Append(';');
                    r.Add(cells.ToString());
                    break;
                }
                default: throw new ArgumentException(l.Verb);
            }
        }
    }
}
