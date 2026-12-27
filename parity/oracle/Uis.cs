using QxTui.Animation;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Widgets;

namespace Oracle;

/// <summary>Whole frames of an app of containers and labels while its tree, its texts and its
/// size change. A frame line answers with the bytes written.</summary>
internal static class Uis
{
    public static void Run(Script s, Reply r)
    {
        var term = new BenchWidgets.Sink();
        var time = new VirtualTimeSource();
        var widgets = new Dictionary<int, Widget>();
        var texts = new Dictionary<int, string>();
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
                    int id = l.Int(), parent = l.Int(), kind = l.Int();
                    int width = l.Int(), height = l.Int(), grow = l.Int(), gap = l.Int(), pad = l.Int();
                    var fg = (ThemeRole)l.Int();
                    int bg = l.Int(), inset = l.Int();
                    texts[id] = l.Text();
                    Widget w = kind == 2
                        ? new Label(() => texts[id], fg, bg < 0 ? null : (ThemeRole)bg) { Inset = inset }
                        : new Container();
                    if (kind != 2) w.Node.Direction = kind == 0 ? FlexDirection.Row : FlexDirection.Column;
                    Size(w, width, height, grow, gap);
                    w.Node.PadX = pad;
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
                case "text": texts[l.Int()] = l.Text(); break;
                case "style":
                    Size(widgets[l.Int()], l.Int(), l.Int(), l.Int(), l.Int());
                    app!.RequestLayout();
                    break;
                case "collapse": widgets[l.Int()].Collapsed = l.Bool(); break;
                case "enable": widgets[l.Int()].Enabled = l.Bool(); break;
                case "resize": term.Resize(l.Int(), l.Int()); break;
                case "tick": time.Advance(TimeSpan.FromMilliseconds(l.Int())); break;
                case "frame":
                    term.Written.ResetWrittenCount();
                    app!.RunFrame();
                    r.Add(term.Written.WrittenSpan.ToArray());
                    break;
                default: throw new ArgumentException(l.Verb);
            }
        }
    }

    private static void Size(Widget w, int width, int height, int grow, int gap)
    {
        w.Node.Width = width < 0 ? null : width;
        w.Node.Height = height < 0 ? null : height;
        w.Node.Grow = grow;
        w.Node.Gap = gap;
    }
}
