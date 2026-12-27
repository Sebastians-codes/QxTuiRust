using System.Collections;
using System.Collections.Concurrent;
using System.Diagnostics.CodeAnalysis;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Text;
using QxTui.Animation;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Render;
using QxTui.Widgets;

namespace Oracle;

/// <summary>A whole app as a script builds and drives it, the same on every run. After "new W H"
/// (the root, id 0, a column) each line is one of:
/// <code>
/// add ID PARENT KIND W H GROW GAP PAD FG BG INSET "text"   KIND 0 row, 1 column, 2 label,
///     3 probe (paints nothing, owns timers, hears messages); W, H, BG -1 for none
/// field ID PARENT W H GROW MULTI MASK "placeholder"   a text field; MASK "" for none
/// value ID "text" | range ID START LENGTH
/// tree ID PARENT W H GROW ROOT DESCEND BAR UNFOCUSED SCROLLOFF "empty" NODES
///     NODES is a count and then, in preorder, each node's
///     DEPTH KEY OPEN ROLE "glyph" GLYPHROLE "label" "detail"; -1 and "" for none
/// kids ID KEY NODES (depths from 1) | open ID KEY 0|1 | label ID KEY "text"
/// top ID                 the first row alone selected, and in view
/// pick ID N KEY... | mark ID KEY 0|1 | clear ID | goto ID KEY | scroll ID N | move ID N
/// remove ID | detach ID | attach PARENT ID | text ID "text"
/// style ID W H GROW GAP | collapse ID 0|1 | enable ID 0|1
/// resize W H            the terminal has a new size
/// tick MS               the clock moves
/// post "LINE"           a message from outside: the next frame's update runs LINE
/// every KEY MS "LINE"   the app's timer: LINE at each step
/// after KEY MS "LINE"   once
/// cancel KEY            of either
/// own ID KEY MS         a timer of probe ID, which ends with it
/// animate KEY ID FROM TO MS EASING REPEAT DELAY   writes the value's bits into label ID
/// to ID "text"          a message for probe ID, dropped when ID was removed
/// job KEY | finish KEY "LINE" | fail KEY "text"   work that ends when the script says
/// external KEEP CODE    hands the terminal to a program that exits with CODE
/// reattach
/// break ID 0|1          probe ID's painting throws
/// flags ID BITS         of a control, KIND 4 (see Control)
/// resizable ID 0..3     no, width, height, both
/// focus ID | blur | tabs 0|1
/// input "bytes"         what the terminal sends, read by the next frame
/// frame                 runs one
/// </code>
/// A frame answers three parts: what happened since the last one, one line each, ending with the
/// next timer's time and whether anything animates; the bytes written since the last one; and the
/// cells.</summary>
internal static class Screens
{
    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_inbox")]
    private static extern ref ConcurrentQueue<object> Inbox(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Method, Name = "set_Pointer")]
    private static extern void SetPointer(App app, Point at);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_blink")]
    private static extern ref IDisposable? Blink(TextField field);

    /// <summary>Drops the repaints a click's flash keeps asking of fields and trees: the port
    /// does not flash yet, and a tree repainted by it would show the pointer where it has
    /// since gone.</summary>
    [DynamicDependency(DynamicallyAccessedMemberTypes.PublicProperties,
        "QxTui.Animation.AnimationScheduler.Running", "QxTui")]
    [UnconditionalSuppressMessage("Trimming", "IL2075", Justification = "kept by the line above")]
    private static void EndFlashes(AnimationScheduler scheduler)
    {
        var running = (IList)typeof(AnimationScheduler)
            .GetField("_running", BindingFlags.Instance | BindingFlags.NonPublic)!
            .GetValue(scheduler)!;
        for (int i = running.Count - 1; i >= 0; i--)
        {
            var write = (Delegate)running[i]!.GetType().GetProperty("Write")!.GetValue(running[i])!;
            if (write.Target is TreeView or TextField) running.RemoveAt(i);
        }
    }

    /// <summary>Stands where a field keeps its blink timer, so that it arms none: the port's
    /// cursor does not blink yet.</summary>
    private sealed class Steady : IDisposable
    {
        public void Dispose() { }
    }

    private sealed record Do(string Line);

    private sealed class Probe : Widget
    {
        public bool Broken;

        public void Own(TimeSpan interval, Action<long> onTick) => Tick(interval, onTick);

        public override void Render(CellBuffer buffer)
        {
            if (Broken) throw new InvalidOperationException("broken");
        }
    }

    private sealed class World : IDisposable
    {
        private readonly Desk _desk;
        private readonly Dictionary<int, Widget> _widgets = [];
        private readonly Dictionary<int, string> _texts = [];
        private readonly HashSet<Widget> _removed = [];
        private readonly Dictionary<int, IDisposable> _timers = [];
        private readonly Dictionary<int, TaskCompletionSource<string>> _jobs = [];
        private readonly StringBuilder _log = new();
        // what fields and trees said, apart from the rest: the port's are delivered later
        private readonly List<string> _events = [];
        private bool _unlit;
        private readonly Dictionary<TreeNode, int> _keys = [];
        private readonly Dictionary<int, TreeNode> _nodes = [];
        private readonly Dictionary<int, string> _labels = [];
        private readonly Dictionary<TreeNode, string> _details = [];
        private int _attaches;

        public World(int width, int height)
        {
            var root = new Container();
            root.Node.Direction = FlexDirection.Column;
            _widgets[0] = root;
            _desk = new Desk(width, height, root.Node);
            _desk.Terminal.Said = Say;
            App.ClipboardWriter = text => _events.Add($"copy {Hex(text)}");
            // nor does a drag resting at an edge scroll in the port yet
            App.DragAutoScrollInterval = TimeSpan.FromDays(1);
            // no mouse has moved, so it is nowhere (parity/DIVERGENCES.md)
            SetPointer(App, new Point(-1, -1));
            App.OnMessage<Do>(m =>
            {
                Say($"update {m.Line}");
                Run(new Line(m.Line));
            });
            App.OnMessage<EffectFault>(f => Say($"fault {f.Error.Message}"));
            App.WidgetError = (w, e) => Say($"widget error {Id(w)} {e.Message}");
            App.KeyPreview = k =>
            {
                Say($"preview {Control.Told(k)}");
                return k.Char == 'q';
            };
            App.OnKey = k =>
            {
                Say($"app key {Control.Told(k)}");
                return true;
            };
            App.OnKeyRelease = k => Say($"app release {Control.Told(k)}");
            App.OnPaste = text =>
            {
                Say($"paste {text}");
                return text.StartsWith('y');
            };
            App.MousePreview = m =>
            {
                Say($"mouse preview {Control.Told(m)}");
                return m.Button == 1;
            };
            App.CtrlWheel += turn => Say($"ctrl wheel {turn}");
            App.FocusChanged += w => Say(w is null ? "focus -" : $"focus {Id(w)}");
            // asking for pastes writes to the terminal, which is no part of a frame
            _desk.Terminal.Written.ResetWrittenCount();
        }

        private App App => _desk.App;

        private void Say(string what) => _log.Append(what).Append('\n');

        private static string Hex(string text) =>
            Convert.ToHexStringLower(Encoding.UTF8.GetBytes(text));

        private int Id(Widget widget) => _widgets.First(p => p.Value == widget).Key;

        public void Run(Line l)
        {
            foreach (var field in _widgets.Values.OfType<TextField>()) Blink(field) ??= new Steady();
            EndFlashes(App.Scheduler);
            switch (l.Verb)
            {
                case "add": Add(l); break;
                case "remove":
                {
                    var w = _widgets[l.Int()];
                    Forget(w);
                    w.Parent?.RemoveChild(w);
                    break;
                }
                case "detach":
                {
                    var w = _widgets[l.Int()];
                    w.Parent?.RemoveChild(w, dispose: false);
                    break;
                }
                case "attach":
                {
                    var parent = _widgets[l.Int()];
                    var w = _widgets[l.Int()];
                    int attach = _attaches++;
                    // left out, and said so the port leaves it out too: a widget taken out
                    // while hovered or pressed keeps looking so here when it comes back
                    // (parity/DIVERGENCES.md)
                    bool under = false;
                    for (var up = parent; up is not null; up = up.Parent) under |= up == w;
                    if (under || Stale(w))
                    {
                        Say($"not attached {attach}");
                        break;
                    }
                    w.Parent?.RemoveChild(w, dispose: false);
                    parent.AddChild(w);
                    break;
                }
                case "text": _texts[l.Int()] = l.Text(); break;
                case "style":
                    Size(_widgets[l.Int()], l.Int(), l.Int(), l.Int(), l.Int());
                    App.RequestLayout();
                    break;
                case "collapse": _widgets[l.Int()].Collapsed = l.Bool(); break;
                case "enable": _widgets[l.Int()].Enabled = l.Bool(); break;
                case "resize": _desk.Terminal.Resize(l.Int(), l.Int()); break;
                case "tick": _desk.Clock.Advance(TimeSpan.FromMilliseconds(l.Int())); break;
                case "post": App.Post(new Do(l.Text())); break;
                case "every":
                {
                    int key = l.Int();
                    var interval = TimeSpan.FromMilliseconds(l.Int());
                    string line = l.Text();
                    _timers[key] = App.Scheduler.Every(interval, n =>
                    {
                        Say($"every {key} {n}");
                        Run(new Line(line));
                    });
                    break;
                }
                case "after":
                {
                    int key = l.Int();
                    var interval = TimeSpan.FromMilliseconds(l.Int());
                    string line = l.Text();
                    _timers[key] = App.Scheduler.Every(interval, _ =>
                    {
                        _timers[key].Dispose();
                        Say($"after {key}");
                        Run(new Line(line));
                    });
                    break;
                }
                case "cancel":
                    if (_timers.Remove(l.Int(), out var timer)) timer.Dispose();
                    break;
                case "own":
                {
                    int id = l.Int(), key = l.Int();
                    var probe = (Probe)_widgets[id];
                    probe.Own(TimeSpan.FromMilliseconds(l.Int()), n => Say($"own {id} {key} {n}"));
                    break;
                }
                case "animate":
                {
                    int key = l.Int(), id = l.Int();
                    float from = l.Int(), to = l.Int();
                    var duration = TimeSpan.FromMilliseconds(l.Int());
                    var easing = (Easing)l.Int();
                    var repeat = (RepeatMode)l.Int();
                    var transition = new Transition(duration, easing, repeat, TimeSpan.FromMilliseconds(l.Int()));
                    App.Scheduler.Animate(from, to, transition, v =>
                    {
                        _texts[id] = BitConverter.SingleToInt32Bits(v).ToString();
                        Say($"animate {key} {_texts[id]}");
                    });
                    break;
                }
                case "to":
                {
                    int id = l.Int();
                    string text = l.Text();
                    App.Invoke(() =>
                    {
                        if (!_removed.Contains(_widgets[id])) Say($"received {id} {text}");
                    });
                    break;
                }
                case "job":
                {
                    var done = new TaskCompletionSource<string>();
                    _jobs[l.Int()] = done;
                    App.Effect(async _ => new Do(await done.Task));
                    break;
                }
                case "finish":
                {
                    int key = l.Int();
                    string line = l.Text();
                    End(key, job => job.SetResult(line));
                    break;
                }
                case "fail":
                {
                    int key = l.Int();
                    string why = l.Text();
                    End(key, job => job.SetException(new InvalidOperationException(why)));
                    break;
                }
                case "external":
                {
                    bool keep = l.Bool();
                    int code = l.Int();
                    var program = new System.Diagnostics.ProcessStartInfo("/bin/sh", ["-c", $"exit {code}"]);
                    Say($"external {App.RunExternal(program, keep)}");
                    break;
                }
                case "reattach": App.Reattach(); break;
                case "flags":
                {
                    var control = (Control)_widgets[l.Int()];
                    control.Set(l.Int());
                    break;
                }
                case "resizable":
                {
                    var w = _widgets[l.Int()];
                    int axes = l.Int();
                    w.Resizable = axes != 0;
                    w.ResizeAxes = (ResizeAxis)axes;
                    break;
                }
                case "focus": App.Focus(_widgets[l.Int()]); break;
                case "blur": App.Focus(null); break;
                case "tabs": App.TabCyclesFocus = l.Bool(); break;
                case "input": _desk.Terminal.Input(Encoding.UTF8.GetBytes(l.Text())); break;
                case "break":
                {
                    var probe = (Probe)_widgets[l.Int()];
                    probe.Broken = l.Bool();
                    probe.Invalidate();
                    break;
                }
                case "unlit": _unlit = true; break;
                case "clipboard": _desk.Clipboard = l.Text(); break;
                case "field": Field(l); break;
                case "value": ((TextField)_widgets[l.Int()]).SetText(l.Text()); break;
                case "range":
                {
                    var field = (TextField)_widgets[l.Int()];
                    field.Select(l.Int(), l.Int());
                    break;
                }
                case "tree": Tree(l); break;
                case "kids":
                {
                    var tree = (TreeView)_widgets[l.Int()];
                    var node = _nodes[l.Int()];
                    node.ClearChildren();
                    Nodes(l, node);
                    tree.Invalidate();
                    break;
                }
                case "open":
                {
                    var tree = (TreeView)_widgets[l.Int()];
                    _nodes[l.Int()].Expanded = l.Bool();
                    tree.Invalidate();
                    break;
                }
                case "label":
                {
                    var tree = (TreeView)_widgets[l.Int()];
                    int key = l.Int();
                    _labels[key] = l.Text();
                    tree.Invalidate();
                    break;
                }
                case "top":
                {
                    var tree = (TreeView)_widgets[l.Int()];
                    var rows = tree.VisibleNodes;
                    if (rows.Count == 0) tree.ClearSelection();
                    else tree.SelectNodes([rows[0]]);
                    tree.ScrollTo(0);
                    break;
                }
                case "pick":
                {
                    var tree = (TreeView)_widgets[l.Int()];
                    var nodes = new TreeNode[l.Int()];
                    for (int i = 0; i < nodes.Length; i++) nodes[i] = _nodes[l.Int()];
                    tree.SelectNodes(nodes);
                    break;
                }
                case "mark":
                {
                    var tree = (TreeView)_widgets[l.Int()];
                    tree.SetMarked(_nodes[l.Int()], l.Bool());
                    break;
                }
                case "clear": ((TreeView)_widgets[l.Int()]).ClearSelection(); break;
                case "goto":
                {
                    var tree = (TreeView)_widgets[l.Int()];
                    tree.ScrollToNode(_nodes[l.Int()]);
                    break;
                }
                case "scroll":
                {
                    var tree = (TreeView)_widgets[l.Int()];
                    tree.ScrollBy(l.Int());
                    break;
                }
                case "move":
                {
                    var tree = (TreeView)_widgets[l.Int()];
                    tree.MoveCursorBy(l.Int());
                    break;
                }
                default: throw new ArgumentException(l.Verb);
            }
        }

        /// <summary>Ends a job and waits for what it posts, which may come from its thread:
        /// the next frame must find it.</summary>
        private void End(int key, Action<TaskCompletionSource<string>> end)
        {
            if (!_jobs.Remove(key, out var job)) return;
            int before = Inbox(App).Count;
            end(job);
            if (!SpinWait.SpinUntil(() => Inbox(App).Count > before, 5000))
                throw new TimeoutException("a job posted nothing");
        }

        private static bool Stale(Widget w) => w.Hovered || w.Pressed || w.Children.Any(Stale);

        private void Add(Line l)
        {
            int id = l.Int(), parent = l.Int(), kind = l.Int();
            int width = l.Int(), height = l.Int(), grow = l.Int(), gap = l.Int(), pad = l.Int();
            var fg = (ThemeRole)l.Int();
            int bg = l.Int(), inset = l.Int();
            _texts[id] = l.Text();
            Widget w = kind switch
            {
                2 => new Label(() => _texts[id], fg, bg < 0 ? null : (ThemeRole)bg) { Inset = inset },
                3 => new Probe(),
                4 => new Control(id, Say, Id),
                _ => new Container(),
            };
            if (kind != 2) w.Node.Direction = kind == 1 ? FlexDirection.Column : FlexDirection.Row;
            Size(w, width, height, grow, gap);
            w.Node.PadX = pad;
            _widgets[id] = w;
            _widgets[parent].AddChild(w);
        }

        private void Field(Line l)
        {
            int id = l.Int(), parent = l.Int();
            int width = l.Int(), height = l.Int(), grow = l.Int();
            var field = new TextField { Multiline = l.Bool() };
            string mask = l.Text();
            if (mask.Length > 0) field.Mask = mask[0];
            string hint = l.Text();
            if (hint.Length > 0) field.Placeholder = hint;
            // the port has no overlays yet, so no edit menu
            field.MenuAt = null;
            field.Changed += text => _events.Add($"changed {id} {Hex(text)}");
            field.Submitted += text => _events.Add($"submitted {id} {Hex(text)}");
            Size(field, width, height, grow, 0);
            _widgets[id] = field;
            _widgets[parent].AddChild(field);
        }

        private void Tree(Line l)
        {
            int id = l.Int(), parent = l.Int();
            int width = l.Int(), height = l.Int(), grow = l.Int();
            bool showRoot = l.Bool(), descend = l.Bool(), bar = l.Bool(), unfocused = l.Bool();
            int scrollOff = l.Int();
            string empty = l.Text();
            int count = l.Int();
            var root = Node(l);
            var tree = new TreeView(root)
            {
                ShowRoot = showRoot,
                MarkDescendants = descend,
                ShowScrollbar = bar,
                CursorVisibleUnfocused = unfocused,
                ScrollOff = scrollOff,
                EmptyText = empty.Length > 0 ? empty : null,
                Detail = n => _details.GetValueOrDefault(n),
                HighlightHoverRow = !_unlit,
                // the port has no timers yet
                DragExpandDelay = TimeSpan.Zero,
                NodeDragOver = (_, node) =>
                    node is not null && _keys[node] % 2 == 0 ? DropEffect.Move : DropEffect.None,
            };
            tree.NodeDropped = (_, node, effect) =>
                _events.Add($"dropped {id} {(node is null ? -1 : _keys[node])} {(int)effect}");
            tree.Activated += node => _events.Add($"activated {id} {_keys[node]}");
            tree.DoubleClicked += node => _events.Add($"double clicked {id} {_keys[node]}");
            tree.Toggled += node => _events.Add($"toggled {id} {_keys[node]}");
            tree.SelectionChanged += node => _events.Add($"selection {id} {_keys[node]}");
            Under(l, root, count - 1);
            Size(tree, width, height, grow, 0);
            _widgets[id] = tree;
            _widgets[parent].AddChild(tree);
        }

        private void Nodes(Line l, TreeNode top) => Under(l, top, l.Int());

        /// <summary><paramref name="count"/> nodes under <paramref name="top"/>, each a
        /// child of the last one a level up.</summary>
        private void Under(Line l, TreeNode top, int count)
        {
            var path = new List<TreeNode> { top };
            for (int i = 0; i < count; i++)
            {
                var node = Node(l, out int depth);
                path.RemoveRange(depth, path.Count - depth);
                path[^1].Add(node);
                path.Add(node);
            }
        }

        private TreeNode Node(Line l) => Node(l, out _);

        private TreeNode Node(Line l, out int depth)
        {
            depth = l.Int();
            int key = l.Int();
            bool open = l.Bool();
            int role = l.Int();
            string glyph = l.Text();
            int glyphRole = l.Int();
            _labels[key] = l.Text();
            string detail = l.Text();
            var node = new TreeNode(() => _labels[key])
            {
                Expanded = open,
                Role = role < 0 ? null : (ThemeRole)role,
                Glyph = glyph.Length > 0 ? glyph : null,
                GlyphRole = glyphRole < 0 ? null : (ThemeRole)glyphRole,
            };
            _nodes[key] = node;
            _keys[node] = key;
            if (detail.Length > 0) _details[node] = detail;
            return node;
        }

        private static void Size(Widget w, int width, int height, int grow, int gap)
        {
            w.Node.Width = width < 0 ? null : width;
            w.Node.Height = height < 0 ? null : height;
            w.Node.Grow = grow;
            w.Node.Gap = gap;
        }

        private void Forget(Widget w)
        {
            _removed.Add(w);
            foreach (var child in _widgets.Values.Where(c => c.Parent == w).ToArray()) Forget(child);
        }

        public void Frame(Reply r)
        {
            App.RunFrame();
            foreach (var said in _events) Say(said);
            _events.Clear();
            var next = App.Scheduler.NextDiscreteDeadline() is { } at ? $"{(long)at.TotalMilliseconds}" : "-";
            Say($"next {next} animating {(App.Scheduler.HasContinuousActive ? 1 : 0)}");
            r.Add(_log.ToString());
            r.Add(_desk.Terminal.Written.WrittenSpan);
            r.Add(Buffers.Dump(App.Back));
            _log.Clear();
            _desk.Terminal.Written.ResetWrittenCount();
        }

        public void Dispose() => _desk.Dispose();
    }

    public static void Run(Script script, Reply reply)
    {
        World? world = null;
        try
        {
            foreach (var l in script.Lines)
            {
                switch (l.Verb)
                {
                    case "new":
                        world?.Dispose();
                        world = new World(l.Int(), l.Int());
                        break;
                    case "frame": world!.Frame(reply); break;
                    default: world!.Run(l); break;
                }
            }
        }
        finally
        {
            world?.Dispose();
        }
    }
}
