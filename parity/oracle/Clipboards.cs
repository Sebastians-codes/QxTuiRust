using System.Text;
using QxTui.Render;
using QxTui.Terminal;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Widgets;

namespace Oracle;

/// <summary>The clipboard's choices and sequence, and who gets Ctrl+C, Ctrl+A and pastes. Lines:
/// <code>
/// tool MAC WAYLAND DISPLAY HAS      WAYLAND: 0 unset, 1 empty, 2 set; HAS: bits of Programs
/// osc "text"
/// new                               an app of a column
/// probe ID BITS                     1 uses keys, 2 has a selection, 4 can select all
/// field ID                          takes pastes
/// focus ID                          -1 for none
/// into 0|1 | takes 0|1              pastes go to the focused input; the app keeps them
/// copy "text"
/// input "bytes" | frame
/// </code>
/// A frame answers what happened, one line each.</summary>
internal static class Clipboards
{
    private static readonly string[] Programs = ["pbcopy", "pbpaste", "wl-copy", "wl-paste", "xclip", "xsel"];

    private sealed class Probe(int id, int bits, Action<string> say) : Widget
    {
        public override void Render(CellBuffer buffer) { }

        public override bool HandleKey(KeyEvent ev)
        {
            say($"key {id} {Control.Told(ev)}");
            return (bits & 1) != 0;
        }

        public override string? SelectedText => (bits & 2) != 0 ? $"of {id} é" : null;

        public override bool SelectAll()
        {
            say($"all {id}");
            return (bits & 4) != 0;
        }
    }

    public static void Run(Script s, Reply r)
    {
        var log = new StringBuilder();
        void Say(string what) => log.Append(what).Append('\n');
        var widgets = new Dictionary<int, Widget>();
        var fields = new SortedDictionary<int, TextField>();
        Desk? desk = null;
        bool into = false, takes = false;
        foreach (var l in s.Lines)
        {
            switch (l.Verb)
            {
                case "tool":
                {
                    var platform = l.Bool() ? Clipboard.Platform.MacOS : Clipboard.Platform.Linux;
                    int wayland = l.Int(), display = l.Int(), has = l.Int();
                    string? Env(string name)
                    {
                        int set = name == "WAYLAND_DISPLAY" ? wayland : name == "DISPLAY" ? display : 0;
                        return set == 0 ? null : set == 1 ? "" : "x";
                    }
                    bool Has(string name) => (has & 1 << Array.IndexOf(Programs, name)) != 0;
                    foreach (var tool in new[] { Clipboard.ChooseTool(platform, Env, Has), Clipboard.ChooseReadTool(platform, Env, Has) })
                        r.Add(tool is var (command, arguments) ? $"{command} {string.Join(' ', arguments)}" : "-");
                    break;
                }
                case "osc": r.Add(Clipboard.Osc52(l.Text())); break;
                case "new":
                {
                    var root = new Container();
                    root.Node.Direction = FlexDirection.Column;
                    widgets[0] = root;
                    desk = new Desk(20, 10, root.Node);
                    var app = desk.App;
                    app.ClipboardWriter = text => Say($"copied {text}");
                    app.OnKey = k =>
                    {
                        Say($"app key {Control.Told(k)}");
                        return true;
                    };
                    app.OnPaste = text =>
                    {
                        Say($"paste {text}");
                        return takes || into && app.PasteIntoFocusedInput(text);
                    };
                    break;
                }
                case "probe":
                {
                    int id = l.Int();
                    var probe = new Probe(id, l.Int(), Say) { Focusable = true };
                    probe.Node.Height = 1;
                    widgets[id] = probe;
                    widgets[0].AddChild(probe);
                    break;
                }
                case "field":
                {
                    int id = l.Int();
                    var field = new TextField();
                    fields[id] = field;
                    widgets[id] = field;
                    widgets[0].AddChild(field);
                    break;
                }
                case "focus":
                {
                    int id = l.Int();
                    desk!.App.Focus(id < 0 ? null : widgets[id]);
                    break;
                }
                case "into": into = l.Bool(); break;
                case "takes": takes = l.Bool(); break;
                case "copy": desk!.App.Copy(l.Text(), announce: false); break;
                case "input": desk!.Terminal.Input(Encoding.UTF8.GetBytes(l.Text())); break;
                case "frame":
                    desk!.App.RunFrame();
                    // Ctrl+C says so in a toast, which is no part of this and, replaced, would
                    // hand the focus back to whoever had it when it opened
                    desk.App.PopOverlay();
                    foreach (var (id, field) in fields)
                    {
                        if (field.Text.Length == 0) continue;
                        Say($"field {id} {field.Text}");
                        field.SetText("");
                    }
                    r.Add(log.ToString());
                    log.Clear();
                    break;
                default: throw new ArgumentException(l.Verb);
            }
        }
        desk?.Dispose();
    }
}
