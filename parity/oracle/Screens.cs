using QxTui.Reactive;
using QxTui.Terminal;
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
/// modal ID BACKDROP BODYROWS OUTSIDE PASS MAX OX OY FW FH FITW FITH "title" "lines" "chips"
///     opens one; FW, FH, FITW -1 for none; lines apart by newlines, chips by '|'
/// menu X Y "title" MAXROWS CENTERED SELECTABLE "items"   opens one, see Items
/// menuof ID "items" | tooltip ID "text" | tipdelay MS
/// close ID | hide ID | show ID | front ID            of an overlay
/// overlays ANIMATE SHADOWS ATTOP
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

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_overlays")]
    private static extern ref List<Widget> Overlays(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_focusBefore")]
    private static extern ref Dictionary<Widget, Widget?> FocusBefore(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_parent")]
    private static extern ref ContextMenuPopup? ParentMenu(ContextMenuPopup menu);

    [UnsafeAccessor(UnsafeAccessorKind.Method, Name = "get_Sideways")]
    private static extern Action<int>? Sideways(ContextMenuPopup menu);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_pressed")]
    private static extern ref Widget? Pressed(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Method, Name = "CycleFocus")]
    private static extern void CycleFocus(App app, int dir);

    [UnsafeAccessor(UnsafeAccessorKind.Method, Name = "HandleSelectionKey")]
    private static extern bool SelectionKey(App app, KeyEvent key, Widget focused);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_entering")]
    private static extern ref Dictionary<Widget, float> Entering(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_hovered")]
    private static extern ref Widget? Hovered(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_hoverItem")]
    private static extern ref object? HoverItem(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_tipShownForItem")]
    private static extern ref bool TipShown(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_roots")]
    private static extern ref List<Widget> Roots(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Method, Name = "RebuildFlat")]
    private static extern void RebuildFlat(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_widgets")]
    private static extern ref List<Widget> Mounted(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_needsLayout")]
    private static extern ref bool NeedsLayout(App app);

    [UnsafeAccessor(UnsafeAccessorKind.Method, Name = "BoxRect")]
    private static extern Rect BoxOf(Prompt prompt, Rect screen);

    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_resizeSettleAt")]
    private static extern ref TimeSpan? ResizeSettleAt(App app);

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

    /// <summary>Nothing on the screen: runs something in each frame between the timers and the
    /// layout, and something once the layout is done, before the painting. It is painted only
    /// where there is a layout: such a frame is composed in any case.</summary>
    private sealed class BeforePainting : Widget
    {
        private readonly Action _laidOut;

        public BeforePainting(Action act, Action laidOut)
        {
            _laidOut = laidOut;
            Watch(() =>
            {
                act();
                if (NeedsLayout(App!)) Invalidate();
                else laidOut();
                return 0;
            });
        }

        public override void Render(CellBuffer buffer) => _laidOut();
    }

    /// <summary>Opens a menu where it is clicked, as an app's own widget would.</summary>
    private sealed class Opener : Widget
    {
        private readonly Func<MenuItem[]> _items;

        public Opener(Func<MenuItem[]> items)
        {
            _items = items;
            Clickable = true;
        }

        private readonly List<ContextMenuPopup> _menus = [];

        public override void OnClick(Point local)
        {
            var menu = new ContextMenuPopup(_items(), Rect.X + local.X, Rect.Y + local.Y, "") { RaisesOnInteract = false };
            _menus.Add(menu);
            App?.PushOverlay(menu);
        }

        // as the port has it: what a widget opened goes when the widget does
        public override void OnDetach()
        {
            foreach (var menu in _menus.ToArray()) App?.PopOverlay(menu);
            _menus.Clear();
        }

        public override void Render(CellBuffer buffer) { }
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
        private bool _quiet;
        private bool _unlit;
        private static readonly FieldInfo HoverRow =
            typeof(Widget).GetField("_hoverRowY", BindingFlags.Instance | BindingFlags.NonPublic)!;
        private readonly Dictionary<TreeNode, int> _keys = [];
        private readonly Dictionary<int, TreeNode> _nodes = [];
        private readonly Dictionary<int, string> _labels = [];
        private readonly Dictionary<TreeNode, string> _details = [];
        private readonly HashSet<Widget> _hidden = [];
        // the original's menus do not say what opened them: the widget the input that did was on
        private readonly Dictionary<ContextMenuPopup, Widget?> _openedFrom = [];
        private Widget? _inputOn;
        private readonly ManualResetEventSlim _work = new(false);
        private int _attaches;

        [DynamicDependency(DynamicallyAccessedMemberTypes.NonPublicFields, typeof(DesktopNotify))]
        public World(int width, int height)
        {
            var root = new Container();
            root.Node.Direction = FlexDirection.Column;
            _widgets[0] = root;
            _desk = new Desk(width, height, root.Node);
            _desk.Terminal.Said = Say;
            App.ClipboardWriter = text =>
            {
                _events.Add($"copy {Hex(text)}");
                BeforeToast();
            };
            typeof(DesktopNotify).GetField("TestSink", BindingFlags.Static | BindingFlags.NonPublic)!
                .SetValue(null, (Action<string, string>)((title, body) => _events.Add($"notice {title} {Hex(body)}")));
            var first = new BeforePainting(HintsInFront, HoldFields);
            App.AddWidget(first);
            // painted before everything else
            Roots(App).Remove(first);
            Roots(App).Insert(0, first);
            RebuildFlat(App);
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
                SayOwed();
                AfterToast();
                Say($"preview {Control.Told(k)} {Held()}");
                _inputOn = App.Focused;
                AfterInput(ListsAlong);
                return k.Char == 'q' || FocusedFirst(k);
            };
            App.OnKey = k =>
            {
                Say($"app key {Control.Told(k)}");
                return true;
            };
            App.OnKeyRelease = k =>
            {
                SayOwed();
                Say($"app release {Control.Told(k)} {Held()}");
            };
            App.OnPaste = text =>
            {
                Say($"paste {text}");
                return text.StartsWith('y');
            };
            App.MousePreview = m =>
            {
                SayOwed();
                AfterToast();
                Say($"mouse preview {Control.Told(m)}");
                _inputOn = App.WidgetAt(m.X, m.Y);
                AfterInput(ListsAlong);
                App.DragRaisesWindows = !InFront(m.X, m.Y);
                return Swallowed(m) || m.Button == 1;
            };
            App.CtrlWheel += turn => Say($"ctrl wheel {turn}");
            App.FocusChanged += w => Say(w is null ? "focus -" : $"focus {Id(w)}");
            // asking for pastes writes to the terminal, which is no part of a frame
            _desk.Terminal.Written.ResetWrittenCount();
        }

        private App App => _desk.App;

        /// <summary>The port lets a focused widget inside an overlay hear a key before that
        /// overlay does (parity/DIVERGENCES.md). The original cannot be told to, so this does
        /// the rest of its key routing in that order.</summary>
        private bool FocusedFirst(KeyEvent key)
        {
            if (App.Focused is not { } focused) return false;
            var stack = Overlays(App);
            Widget? around = focused.Parent;
            while (around is not null && !stack.Contains(around)) around = around.Parent;
            // a prompt hands its field the key itself, keeping Enter and Esc
            if (around is null || around is Prompt && key.Key is Key.Enter or Key.Escape) return false;
            var offered = false;
            for (int i = stack.Count - 1; i >= 0; i--)
            {
                if (i >= stack.Count) continue;
                var overlay = stack[i];
                if (overlay == around)
                {
                    if (To(focused, key) || SelectionKey(App, key, focused)) return true;
                    offered = true;
                    if (i >= stack.Count || stack[i] != overlay) continue;
                }
                if (To(overlay, key)) return true;
            }
            if (key.Key is Key.Tab or Key.BackTab && App.TabCyclesFocus)
            {
                CycleFocus(App, key.Key == Key.Tab ? 1 : -1);
                return true;
            }
            if (App.Focused is { } now && !(offered && now == focused) && To(now, key)) return true;
            if (App.Focused is { } selectable && !(offered && selectable == focused)
                && SelectionKey(App, key, selectable)) return true;
            App.OnKey!(key);
            return true;
        }

        private bool To(Widget widget, KeyEvent key)
        {
            if (!widget.IsEnabled) return false;
            try { return widget.HandleKey(key); }
            catch (Exception e)
            {
                App.WidgetError!(widget, e);
                return true;
            }
        }

        private string Held()
        {
            var k = App.Keys;
            bool[] bits =
            [
                k.Shift, k.Ctrl, k.Alt, k.AnyDown, k.IsDown(Key.Enter), k.IsDown(Key.Tab), k.IsDown(Key.BackTab),
                k.IsDown(Key.Space), k.IsDown(Key.Up), k.IsDown(Key.Shift), k.IsDown(Key.Char), k.IsDown(' '),
                k.IsDown('a'), k.IsDown('A'), k.IsDown('b'), k.IsDown('é'), k.IsDown('É'), k.IsDown('1'),
                k.IsDown('q'),
            ];
            return $"held {k.Count} {string.Concat(bits.Select(b => b ? '1' : '0'))}";
        }

        private void Say(string what) => _log.Append(what).Append('\n');

        private static string Hex(string text) =>
            Convert.ToHexStringLower(Encoding.UTF8.GetBytes(text));

        // a widget the script did not make, as a prompt's field, goes by the one it lies in
        private int Id(Widget widget)
        {
            for (var at = widget; ; at = at.Parent!)
                foreach (var pair in _widgets)
                    if (pair.Value == at) return pair.Key;
        }

        public void Run(Line l)
        {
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
                case "resize": Resize(l.Int(), l.Int()); break;
                case "tick": _desk.Clock.Advance(TimeSpan.FromMilliseconds(l.Int())); break;
                case "post": App.Post(new Do(l.Text())); break;
                case "every":
                {
                    int key = l.Int();
                    var interval = TimeSpan.FromMilliseconds(l.Int());
                    string line = l.Text();
                    _timers[key] = App.Scheduler.Every(interval, _ =>
                    {
                        Say($"every {key}");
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
                    var program = new System.Diagnostics.ProcessStartInfo("/bin/sh", ["-c", code < 0 ? $"kill {code} $$" : $"exit {code}"]);
                    Say($"external {App.RunExternal(program, keep)}");
                    break;
                }
                case "reattach": App.Reattach(); break;
                case "releases": App.KeyReleases = l.Bool(); break;
                case "kitty": App.KittyKeyboard = l.Bool(); break;
                case "held": Say($"{Held()} available {(App.KeyReleasesAvailable ? 1 : 0)}"); break;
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
                case "input":
                    // the original paints a tree for the pointer only when its row number
                    // changes (parity/DIVERGENCES.md, "Tree view")
                    if (!_unlit)
                        foreach (var tree in _widgets.Values.OfType<TreeView>())
                            HoverRow.SetValue(tree, int.MinValue);
                    _desk.Terminal.Input(Encoding.UTF8.GetBytes(l.Text()));
                    break;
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
                case "split": Split(l); break;
                case "strip": Strip(l); break;
                case "mbar": Bar(l); break;
                case "mopen":
                {
                    int id = l.Int();
                    ((MenuBar)_widgets[id]).Open(l.Int());
                    break;
                }
                case "mmenus":
                {
                    int id = l.Int();
                    ((MenuBar)_widgets[id]).SetMenus(Menus(l, _bars[id]));
                    break;
                }
                case "mtitle":
                {
                    int id = l.Int(), menu = l.Int();
                    _bars[id].Titles[menu] = l.Text();
                    _widgets[id].Invalidate();
                    break;
                }
                case "mbutton":
                {
                    int id = l.Int(), side = l.Int(), at = l.Int();
                    var states = side == 0 ? _bars[id].Leading : _bars[id].Trailing;
                    states[at][0] = (l.Int(), l.Bool());
                    _widgets[id].Invalidate();
                    break;
                }
                case "mstate":
                {
                    int id = l.Int();
                    var bar = (MenuBar)_widgets[id];
                    Say($"bar {id} open {bar.OpenIndex} tip {bar.HoveredTooltip}");
                    break;
                }
                case "tabsel":
                {
                    int id = l.Int();
                    _setting = true;
                    _selected[id].Set(l.Int());
                    _setting = false;
                    break;
                }
                case "titles":
                {
                    int id = l.Int();
                    var titles = _titles[id];
                    titles.Clear();
                    for (int n = l.Int(); n > 0; n--) titles.Add(l.Text());
                    _widgets[id].Invalidate();
                    break;
                }
                case "tabat":
                {
                    int id = l.Int(), x = l.Int();
                    Say($"tab at {id} {x} {((TabStrip)_widgets[id]).TabAt(x)}");
                    break;
                }
                case "panel": AddPanel(l); break;
                case "divider": AddDivider(l); break;
                case "fold":
                {
                    var panel = (Panel)_widgets[l.Int()];
                    _quiet = true;
                    panel.IsCollapsed = l.Bool();
                    _quiet = false;
                    break;
                }
                case "collapsible": ((Panel)_widgets[l.Int()]).Collapsible = l.Bool(); break;
                case "line": ((Divider)_widgets[l.Int()]).Size.Set(l.Int()); break;
                case "sized":
                {
                    int at = l.Int();
                    Say($"sized {at} {((Divider)_widgets[at]).Size.Value}");
                    break;
                }
                case "on":
                {
                    // the mouse on a widget, `dx` cells from its left edge, or from its right
                    // one when negative
                    var r = _widgets[l.Int()].Rect;
                    int dx = l.Int(), dy = l.Int(), code = l.Int();
                    bool up = l.Bool();
                    int x = (dx < 0 ? r.Right : r.X) + dx, y = r.Y + dy;
                    _desk.Terminal.Input(Encoding.ASCII.GetBytes($"\e[<{code};{Math.Max(x, 0) + 1};{Math.Max(y, 0) + 1}{(up ? 'm' : 'M')}"));
                    break;
                }
                case "ratio": ((Split)_widgets[l.Int()]).Ratio.Value = l.Int() / 100f; break;
                case "mins":
                {
                    var split = (Split)_widgets[l.Int()];
                    (split.MinFirst, split.MinSecond) = (l.Int(), l.Int());
                    split.Invalidate();
                    break;
                }
                case "dirty": _widgets[l.Int()].Invalidate(); break;
                case "share":
                {
                    int at = l.Int();
                    Say($"share {at} {BitConverter.SingleToInt32Bits(((Split)_widgets[at]).Ratio.Value)}");
                    break;
                }
                case "at":
                {
                    // the mouse on a split's line, or `off` cells from it
                    var split = (Split)_widgets[l.Int()];
                    int along = l.Int(), off = l.Int(), code = l.Int();
                    var first = split.Children[0].Rect;
                    int x = split.Stacked ? split.Rect.X + along : first.Right + off;
                    int y = split.Stacked ? first.Bottom + off : split.Rect.Y + along;
                    _desk.Terminal.Input(Encoding.ASCII.GetBytes($"\e[<{code};{Math.Max(x, 0) + 1};{Math.Max(y, 0) + 1}M"));
                    break;
                }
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
                case "modal": OpenModal(l); break;
                case "picker": OpenPicker(l); break;
                case "prompt": OpenPrompt(l); break;
                case "finder": OpenFinder(l); break;
                case "settings": OpenSettings(l); break;
                case "sfilter": ((SettingsView)_widgets[l.Int()]).Filter = l.Text(); break;
                case "sselect": ((SettingsView)_widgets[l.Int()]).Select(l.Text()); break;
                // the original ranks and spins for a finder that is no longer on screen
                // (parity/DIVERGENCES.md), so those are told nothing
                case "fitems" or "fadd" or "floading":
                {
                    var finder = (Finder)_widgets[l.Int()];
                    bool open = Overlays(App).Contains(finder);
                    if (l.Verb == "floading")
                    {
                        bool loading = l.Bool();
                        if (open) finder.Loading = loading;
                        break;
                    }
                    var rows = Rows(l.Text());
                    if (!open) break;
                    if (l.Verb == "fitems") finder.SetItems(rows);
                    else finder.AddItems(rows);
                    break;
                }
                // previews and searches wait for this, as the port's held jobs do; then whatever
                // runs off the frame thread has ended and posted what it found
                case "work":
                {
                    _work.Set();
                    SpinWait.SpinUntil(Idle);
                    _work.Reset();
                    break;
                }
                case "items": _texts[l.Int()] = l.Text(); break;
                case "menu":
                {
                    int x = l.Int(), y = l.Int();
                    string title = l.Text();
                    int most = l.Int();
                    bool centered = l.Bool(), selectable = l.Bool();
                    var pushed = new ContextMenuPopup(Items(l.Text()), x, y, title)
                    {
                        MaxRows = most < 0 ? null : most,
                        Centered = centered,
                        Selectable = selectable,
                        RaisesOnInteract = false,
                    };
                    App.PushOverlay(pushed);
                    _openedFrom[pushed] = null;
                    break;
                }
                case "guide":
                {
                    int id = l.Int();
                    int inset = l.Int(), widest = l.Int();
                    string title = l.Text();
                    var guide = new KeyGuide(title, Keys(l.Text())) { BottomInset = inset, MaxLabelWidth = widest };
                    _widgets[id] = guide;
                    _texts[id] = "";
                    App.PushOverlay(guide);
                    break;
                }
                case "gshow":
                {
                    var guide = (KeyGuide)_widgets[l.Int()];
                    string title = l.Text();
                    guide.Show(title, Keys(l.Text()));
                    break;
                }
                case "menuof":
                {
                    var w = _widgets[l.Int()];
                    string items = l.Text();
                    w.MenuAt = at =>
                    {
                        _asked = w;
                        return [new MenuItem($"{at.X},{at.Y}", Act: () => Say("picked at")), .. Items(items)];
                    };
                    break;
                }
                case "tooltip":
                {
                    var w = _widgets[l.Int()];
                    string text = l.Text();
                    w.Tooltip = text.Length == 0 ? null : text;
                    break;
                }
                case "tipdelay": App.TooltipDelayMs = l.Int(); break;
                case "toast":
                {
                    var kind = (ToastKind)l.Int();
                    int lasts = l.Int();
                    BoxStyle[] frames = [BoxStyles.Rounded, BoxStyles.Single, BoxStyles.Double, BoxStyles.Heavy];
                    var frame = frames[l.Int()];
                    bool desktop = l.Bool();
                    string title = l.Text(), text = l.Text();
                    BeforeToast();
                    App.Toast(text, kind, lasts, frame, desktop, title.Length == 0 ? null : title);
                    AfterToast(lasts);
                    break;
                }
                case "toasts":
                {
                    App.ToastPlacement = (ToastPlacement)l.Int();
                    App.DesktopNotifications = l.Bool();
                    App.DesktopNotifyTitle = l.Text();
                    // from this cell on, and so many columns and rows less than the screen has
                    int x = l.Int(), y = l.Int(), w = l.Int(), h = l.Int();
                    App.ToastArea = screen => new Rect(x, y, screen.W - w, screen.H - h);
                    break;
                }
                case "close":
                {
                    var w = _widgets[l.Int()];
                    if (Overlays(App).Contains(w) || _hidden.Remove(w))
                    {
                        Forget(w);
                        if (Overlays(App).Contains(w)) App.PopOverlay(w);
                    }
                    break;
                }
                case "hide":
                {
                    var w = _widgets[l.Int()];
                    if (!Overlays(App).Contains(w)) break;
                    App.PopOverlay(w, dispose: false);
                    Unmarked(w);
                    _hidden.Add(w);
                    break;
                }
                case "show":
                {
                    var w = _widgets[l.Int()];
                    if (_hidden.Remove(w)) App.PushOverlay(w);
                    break;
                }
                case "front": App.BringToFront(_widgets[l.Int()]); ListsAlong(); break;
                case "overlays":
                    App.AnimateOverlays = l.Bool();
                    App.OverlayShadows = l.Bool();
                    App.OverlaysAtTop = l.Bool();
                    App.RequestLayout();
                    break;
                case "shading":
                {
                    bool soft = l.Bool(), tinted = l.Bool();
                    App.Theme = App.Theme with
                    {
                        ShadowStyle = soft ? ShadowStyle.Soft : ShadowStyle.Block,
                        Shadow = tinted ? App.Theme.Border : null,
                    };
                    break;
                }
                default: throw new ArgumentException(l.Verb);
            }
        }

        /// <summary>"key=label" apart by '|', with '+' before one that leads on.</summary>
        private static KeyGuide.Entry[] Keys(string spec) => spec.Length == 0 ? [] :
        [
            .. spec.Split('|').Select(one =>
            {
                bool group = one.StartsWith('+');
                var parts = one[(group ? 1 : 0)..].Split('=', 2);
                return new KeyGuide.Entry(parts[0], parts[1], group);
            }),
        ];

        private MenuItem[] Items(string spec) => [.. spec.Split('|').Select(Item)];

        /// <summary>"-" a separator; else the label, with '!' before it when disabled, '>' after
        /// it for a submenu of two, ";hint" and "*k" for a key.</summary>
        private MenuItem Item(string spec)
        {
            if (spec == "-") return MenuItem.Separator;
            char? key = null;
            string? hint = null;
            if (spec.IndexOf('*') is var star and >= 0) (spec, key) = (spec[..star], spec[star + 1]);
            if (spec.IndexOf(';') is var semi and >= 0) (spec, hint) = (spec[..semi], spec[(semi + 1)..]);
            bool enabled = !spec.StartsWith('!');
            if (!enabled) spec = spec[1..];
            if (spec.EndsWith('>'))
            {
                string label = spec[..^1];
                return new MenuItem(label, Enabled: enabled, Hint: hint, Key: key)
                {
                    Submenu = [Item($"{label}a"), Item($"{label}b longer")],
                };
            }
            string picked = spec;
            return new MenuItem(spec, Act: () => Say($"picked {picked}"), Enabled: enabled, Hint: hint, Key: key);
        }

        /// <summary>The port's widgets are heard after the call they speak in, so a
        /// cancelled prompt's word follows the focus it gave back
        /// (parity/DIVERGENCES.md).</summary>
        private readonly List<string> _owed = [];

        public void SayOwed()
        {
            foreach (var owed in _owed) Say(owed);
            _owed.Clear();
        }

        private void OpenPicker(Line l)
        {
            int id = l.Int();
            bool search = l.Bool(), creates = l.Bool(), commands = l.Bool(), stays = l.Bool();
            string title = l.Text();
            _texts[id] = l.Text();
            IReadOnlyList<string> Lines() => _texts[id].Length == 0 ? [] : _texts[id].Split('|');
            Picker picker = null!;
            // unless it stays open, the port's closes before it is heard (parity/DIVERGENCES.md)
            void Answer(string said)
            {
                if (!stays) App.PopOverlay(picker);
                Say(said);
            }
            picker = new Picker(title, Lines,
                (row, query) => Answer($"picked {id} {row} {query}"),
                commands ? (c, row, query) => Say($"key {id} {(int)c} {row} {query}") : null,
                search ? q => [.. Lines().Where(line => line.Contains(q, StringComparison.Ordinal))] : null,
                creates ? name => Answer($"created {id} {name}") : null) { RaisesOnInteract = false };
            _widgets[id] = picker;
            App.PushOverlay(picker);
        }

        private void OpenPrompt(Line l)
        {
            int id = l.Int();
            bool secret = l.Bool();
            string title = l.Text(), placeholder = l.Text(), text = l.Text();
            var prompt = new Prompt(title, placeholder, answer => Say($"submit {id} {answer}"))
            {
                Secret = secret,
                Text = text,
                Cancelled = () => _owed.Add($"cancel {id}"),
                Changed = now => Say($"changed {id} {now}"),
            };
            _widgets[id] = prompt;
            _texts[id] = "";
            App.PushOverlay(prompt);
        }

        private void Resize(int width, int height) => _desk.Terminal.Resize(width, height);

        private (int, int) _size;

        // as the port has it: a right click's menu goes with a screen of another size, where
        // the pointer's cell names no place (parity/DIVERGENCES.md). There and back between two
        // frames is no other size: the port looks once, as its turn begins
        private void HeedSize()
        {
            var size = (_desk.Terminal.Width, _desk.Terminal.Height);
            if (size != _size)
                foreach (var menu in Overlays(App).OfType<ContextMenuPopup>().ToArray())
                    if (menu.RaisesOnInteract && ParentMenu(menu) is null && Sideways(menu) is null)
                        App.PopOverlay(menu);
            _size = size;
        }

        // the widget a right click asked last, and which one each such menu is for
        private Widget? _asked;
        private readonly Dictionary<ContextMenuPopup, Widget> _menuOf = [];

        // and with the widget it is for
        private void MenusGoAlong()
        {
            if (_asked is { } asked)
            {
                _asked = null;
                _menuOf[Overlays(App).OfType<ContextMenuPopup>().Last()] = asked;
            }
            foreach (var (menu, of) in _menuOf.ToArray())
                if (!OnScreen(of))
                {
                    _menuOf.Remove(menu);
                    App.PopOverlay(menu);
                }
        }

        private bool OnScreen(Widget w)
        {
            while (w.Parent is { } parent) w = parent;
            return w == _widgets[0] || Overlays(App).Contains(w);
        }

        // a drag and its release belong to a widget that captured the press, else they go by
        // where they are
        private bool Swallowed(MouseEvent m)
        {
            if (m.Kind == MouseKind.Press) return (_usedUp = TooEarly(m)) || Shielded(m);
            if (m.Kind == MouseKind.Release && _usedUp) return !(_usedUp = false);
            if (m.Kind is MouseKind.Release or MouseKind.Motion)
            {
                // a release lost ends the drag in both, and the motion that told of it is heard
                // by nothing beside a modal
                if (App.Drag is not null)
                {
                    if (m.Kind != MouseKind.Motion || m.Button != 3 || !Shielded(m)) return false;
                    App.CancelDrag();
                    return true;
                }
                if (Pressed(App) is { CapturesMouse: true }) return false;
            }
            return Shielded(m);
        }

        private void Uncover()
        {
            foreach (var widget in _covered) widget.OutsideClickCloses = true;
            _covered.Clear();
        }

        /// <summary>The overlays a frame has shown, and whether the last press was used up.</summary>
        private readonly HashSet<Widget> _seen = [];
        private bool _usedUp;

        /// <summary>A closed overlay is unseen again when it comes back.</summary>
        public void ForgetClosed()
        {
            MenusGoAlong();
            _seen.IntersectWith(Overlays(App));
            HandOn();
        }

        /// <summary>Who had the keyboard when each open overlay opened, at the last look.</summary>
        private readonly Dictionary<Widget, Widget?> _had = [];

        // as the port has it: an overlay that would give the keyboard into one that has closed
        // gives it where that one would have (parity/DIVERGENCES.md)
        private void HandOn()
        {
            var had = FocusBefore(App);
            foreach (var (gone, before) in _had)
            {
                if (had.ContainsKey(gone)) continue;
                foreach (var other in had.Keys.ToArray())
                    for (var at = had[other]; at is not null; at = at.Parent)
                        if (at == gone)
                        {
                            had[other] = before;
                            break;
                        }
            }
            _had.Clear();
            foreach (var (overlay, before) in had) _had[overlay] = before;
        }

        // as the port has it: a press that came before a pop-up was on screen chooses and
        // closes nothing (parity/DIVERGENCES.md)
        private bool TooEarly(MouseEvent m)
        {
            Uncover();
            var open = Overlays(App);
            for (int i = open.Count - 1; i >= 0; i--)
            {
                var overlay = open[i];
                bool modal = overlay is Prompt or Modal { Backdrop: not ModalBackdrop.None };
                if (!_seen.Contains(overlay))
                {
                    if (overlay is TooltipBox || overlay.GetType().Name == "SuggestionPopup") continue;
                    if (modal || overlay.OutsideClickCloses || overlay.OwnsPoint(m.X, m.Y)) return true;
                }
                else if (modal || overlay.OutsideClickCloses || overlay.OwnsPoint(m.X, m.Y)) return false;
            }
            return false;
        }

        /// <summary>The overlays below a modal that a press beside would have closed.</summary>
        private readonly List<Widget> _covered = [];

        // as the port has it: nothing beside a prompt is pressed or hovered, and a press closes
        // nothing under a modal (parity/DIVERGENCES.md)
        private bool Shielded(MouseEvent m)
        {
            Uncover();
            var open = Overlays(App);
            bool under = false;
            for (int i = open.Count - 1; i >= 0; i--)
            {
                var overlay = open[i];
                if (under)
                {
                    if (overlay.OutsideClickCloses)
                    {
                        overlay.OutsideClickCloses = false;
                        _covered.Add(overlay);
                    }
                }
                else if (overlay.OwnsPoint(m.X, m.Y)) return false;
                else if (overlay is Prompt) return true;
                // one that closes on this press ends the walk by itself
                else if (overlay.OutsideClickCloses && m.Kind == MouseKind.Press) return false;
                else under = overlay is Modal { Backdrop: not ModalBackdrop.None };
            }
            return false;
        }

        private static bool Idle()
        {
            ThreadPool.GetAvailableThreads(out int free, out _);
            ThreadPool.GetMaxThreads(out int most, out _);
            return free == most && ThreadPool.PendingWorkItemCount == 0;
        }

        private static List<FinderItem> Rows(string spec) =>
            [.. (spec.Length == 0 ? [] : spec.Split('|')).Select(Row)];

        /// <summary>A row with the trimmings its text asks for.</summary>
        private static FinderItem Row(string text)
        {
            int hash = text.IndexOf('#'), mark = text.IndexOf('^');
            return new FinderItem(text)
            {
                Detail = hash < 0 ? null : text[(hash + 1)..],
                Icon = text.StartsWith('*') ? "◆" : null,
                IconColor = text.StartsWith("**", StringComparison.Ordinal) ? 9 : -1,
                EmphasisFrom = text.LastIndexOf('/') + 1,
                Completion = text.EndsWith('/') ? text : null,
                Marks = mark < 0 ? null : [(mark, Math.Min(2, text.Length - mark))],
            };
        }

        private static FinderPreview? PreviewOf(FinderItem item)
        {
            string text = item.Text;
            if (text.StartsWith('z')) return null;
            if (text.StartsWith('y')) throw new InvalidOperationException($"no preview of {text}");
            int lines = 3 + text.Length * 3;
            var code = string.Join('\n', Enumerable.Range(0, lines).Select(i =>
                i % 5 == 4 ? $"\t/* {text} */\r" : $"var s{i} = \"{text}\" + {i}; // {text}"));
            return new FinderPreview(code)
            {
                Language = text.Contains('c') ? "x.cs" : text.Contains('a') ? "markdown" : null,
                Line = text.Length % 4 == 0 ? -1 : text.Length * 2 % lines,
                Column = text.Length % 3 * 2,
                Length = text.Length % 5,
                FirstLineNumber = text.Length % 2 == 0 ? 1 : 97,
                Title = text.Contains('#') ? $"of {text}" : null,
            };
        }

        private static async Task Search(string query, FinderSink sink, CancellationToken cancel)
        {
            await Task.CompletedTask;
            if (query.StartsWith('x')) throw new InvalidOperationException($"cannot search {query}");
            for (int i = 0; i <= query.Length % 5; i++)
            {
                string prefix = i % 2 == 0 ? $"src/a{i}.cs:{i + 1}: " : $"tests/Edq.Tests/EditorBatteriesTests.cs:{i}: ";
                string text = prefix + (i % 3 == 0 ? "" : "// some words that run on before ") + query + " and after it";
                sink.Add(new FinderItem(text)
                {
                    EmphasisFrom = prefix.Length,
                    Marks = [(text.IndexOf(query, prefix.Length, StringComparison.Ordinal), query.Length)],
                });
            }
        }

        private void OpenFinder(Line l)
        {
            int id = l.Int();
            bool search = l.Bool(), when = l.Bool(), preview = l.Bool();
            int limit = l.Int(), most = l.Int(), least = l.Int();
            string title = l.Text(), items = l.Text();
            var finder = new Finder(title)
            {
                RaisesOnInteract = false,
                RankInPlaceLimit = limit,
                MaxResults = most,
                MinSearchLength = least,
                SearchDelay = TimeSpan.Zero,
                Search = !search ? null : (query, sink, cancel) =>
                {
                    _work.Wait();
                    return Search(query, sink, cancel);
                },
                SearchWhen = when ? q => q.StartsWith('a') : null,
                // one that was overtaken gives up, as one that looks at its token does: what
                // it would have answered is not kept
                Preview = !preview ? null : (item, cancel) =>
                {
                    _work.Wait();
                    cancel.ThrowIfCancellationRequested();
                    return PreviewOf(item);
                },
                Picked = (item, query) => Say($"picked {id} {item.Text} {query}"),
                Cancelled = () => _owed.Add($"cancel {id}"),
                SelectionChanged = item => _events.Add($"selected {id} {item?.Text ?? "-"}"),
            };
            finder.SetItems(Rows(items));
            _widgets[id] = finder;
            _texts[id] = "";
            App.PushOverlay(finder);
        }

        /// <summary>A settings page, over the screen or (with a parent) in a layout. A section's line is "=title", a setting's
        /// the kind, title, description, keywords and what the kind needs, by ';'.</summary>
        private void OpenSettings(Line l)
        {
            int id = l.Int(), parent = l.Int(), grow = l.Int();
            int maxW = l.Int(), maxH = l.Int(), side = l.Int();
            string title = l.Text(), spec = l.Text();
            var sections = new List<SettingsSection>();
            var items = new List<Setting>();
            foreach (var part in spec.Length == 0 ? [] : spec.Split('|'))
            {
                if (part.StartsWith('='))
                {
                    items = [];
                    sections.Add(new SettingsSection(part[1..], items));
                    continue;
                }
                var f = part.Split(';');
                string name = f[1];
                string? description = f[2].Length == 0 ? null : f[2];
                string? keywords = f[3].Length == 0 ? null : f[3];
                string at = $"{sections.Count - 1} {items.Count}";
                void Set(int value) => Say($"set {id} {at} {value}");
                switch (f[0])
                {
                    case "t":
                    {
                        bool on = f[4] == "1";
                        items.Add(new ToggleSetting(name, () => on, v => { on = v; Set(v ? 1 : 0); }, description) { Keywords = keywords });
                        break;
                    }
                    case "c":
                    {
                        int current = int.Parse(f[4]);
                        string[] options = f[5].Length == 0 ? [] : f[5].Split(',');
                        items.Add(new ChoiceSetting(name, options, () => current, v => { current = v; Set(v); }, description) { Keywords = keywords });
                        break;
                    }
                    case "n":
                    {
                        int value = int.Parse(f[4]);
                        items.Add(new NumberSetting(name, int.Parse(f[5]), int.Parse(f[6]), () => value, v => { value = v; Set(v); }, description)
                        {
                            Keywords = keywords,
                            Step = int.Parse(f[7]),
                            Unit = f[8].Length == 0 ? null : f[8],
                        });
                        break;
                    }
                    default:
                        items.Add(new ActionSetting(name, f[4], () => Say($"run {id} {at}"), description) { Keywords = keywords });
                        break;
                }
            }
            var page = new SettingsView(title, sections)
            {
                MaxWidth = maxW,
                MaxHeight = maxH,
                SectionsWidth = side,
                Closed = () => _owed.Add($"closed {id}"),
                Changed = setting =>
                {
                    for (int s = 0; s < sections.Count; s++)
                        for (int i = 0; i < sections[s].Items.Count; i++)
                            if (ReferenceEquals(sections[s].Items[i], setting)) Say($"changed {id} {s} {i}");
                },
            };
            _widgets[id] = page;
            _texts[id] = "";
            if (parent < 0)
            {
                App.PushOverlay(page);
                return;
            }
            Size(page, -1, -1, grow, 0);
            _widgets[parent].AddChild(page);
        }

        private void OpenModal(Line l)
        {
            int id = l.Int();
            var backdrop = (ModalBackdrop)l.Int();
            int rows = l.Int();
            bool outside = l.Bool(), pass = l.Bool(), max = l.Bool();
            int ox = l.Int(), oy = l.Int(), fw = l.Int(), fh = l.Int(), fitW = l.Int(), fitH = l.Int();
            string title = l.Text(), text = l.Text(), labels = l.Text();
            string[] lines = text.Length == 0 ? [] : text.Split('\n');
            var chips = labels.Length == 0
                ? []
                : labels.Split('|').Select((label, i) => new ChipAction(label, Act: () => Say($"chip {id} {i}"))).ToArray();
            var modal = new Modal(title, () => lines, dim: backdrop != ModalBackdrop.None, chips: chips, backdrop: backdrop)
            {
                BodyRows = rows,
                OutsideClickCloses = outside,
                PassKeys = pass,
                Maximized = max,
                OffsetX = ox,
                OffsetY = oy,
                ForceW = fw < 0 ? null : fw,
                ForceH = fh < 0 ? null : fh,
            };
            if (fitW >= 0) modal.FitBody = () => (fitW, fitH);
            modal.Moved += () => Say($"modal moved {id}");
            _widgets[id] = modal;
            _texts[id] = "";
            App.PushOverlay(modal);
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

        // as the port has it: what is hidden under the pointer keeps no hover or press
        // (parity/DIVERGENCES.md)
        private static void Unmarked(Widget w)
        {
            (w.Hovered, w.Pressed) = (false, false);
            foreach (var child in w.Children) Unmarked(child);
        }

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
                5 => new Opener(() => Items(_texts[id])),
                _ => new Container(),
            };
            if (kind != 2) w.Node.Direction = kind == 1 ? FlexDirection.Column : FlexDirection.Row;
            Size(w, width, height, grow, gap);
            w.Node.PadX = pad;
            _widgets[id] = w;
            if (_widgets[parent] is Modal modal) modal.Body = w;
            else _widgets[parent].AddChild(w);
        }

        private readonly Dictionary<int, List<string>> _titles = [];
        private readonly Dictionary<int, BarState> _bars = [];
        private readonly Dictionary<int, Signal<int>> _selected = [];
        // the script's own selecting is no news
        private bool _setting;

        private void Strip(Line l)
        {
            int id = l.Int(), parent = l.Int();
            int width = l.Int(), height = l.Int(), grow = l.Int();
            bool closable = l.Bool(), addable = l.Bool(), movable = l.Bool(), dragOut = l.Bool();
            bool focusable = l.Bool(), tips = l.Bool(), accepts = l.Bool();
            var titles = new List<string>();
            for (int n = l.Int(); n > 0; n--) titles.Add(l.Text());
            var selected = new Signal<int>(0);
            int was = 0;
            selected.Subscribe(i =>
            {
                // the wheel over a strip with no tabs selects -1 here, and nothing in the port
                // (parity/DIVERGENCES.md)
                if (i < 0)
                {
                    selected.Set(was);
                    return;
                }
                if (!_setting && i != was) _events.Add($"tab selected {id} {i}");
                was = i;
            });
            var strip = new TabStrip(selected, () => titles) { DragOut = dragOut, Focusable = focusable };
            if (closable)
                strip.Closed = i =>
                {
                    if ((uint)i >= (uint)titles.Count) return;
                    _events.Add($"tab closed {id} {i}");
                    titles.RemoveAt(i);
                };
            if (addable) strip.Added = () => _events.Add($"tab added {id}");
            if (movable)
                strip.Moved = (from, to) =>
                {
                    _events.Add($"tab moved {id} {from} {to}");
                    var title = titles[from];
                    titles.RemoveAt(from);
                    titles.Insert(to, title);
                };
            if (tips)
                strip.TooltipOf = item => (int)item < titles.Count ? $"tip {titles[(int)item]}" : null;
            if (accepts)
            {
                strip.Accepts = s => s.Payload is TabDrag ? DropEffect.Copy : DropEffect.None;
                strip.DroppedAt = (s, slot) => _events.Add($"tab dropped {id} {slot}");
            }
            Size(strip, width, height, grow, 0);
            _texts[id] = "";
            _titles[id] = titles;
            _selected[id] = selected;
            _widgets[id] = strip;
            _widgets[parent].AddChild(strip);
        }

        private void Bar(Line l)
        {
            int id = l.Int(), parent = l.Int();
            int width = l.Int(), height = l.Int(), grow = l.Int();
            bool hover = l.Bool(), shortcuts = l.Bool(), search = l.Bool();
            string text = l.Text();
            var state = new BarState();
            var leading = Buttons(l, id, "lead", state.Leading);
            var trailing = Buttons(l, id, "trail", state.Trailing);
            var bar = new MenuBar(Menus(l, state))
            {
                OpenOnHover = hover,
                Shortcuts = shortcuts,
                Leading = leading,
                Trailing = trailing,
            };
            if (search)
            {
                bar.Search = () => text;
                bar.SearchClicked = () => _events.Add($"bar search {id}");
            }
            Size(bar, width, height, grow, 0);
            _texts[id] = "";
            _bars[id] = state;
            _widgets[id] = bar;
            _widgets[parent].AddChild(bar);
        }

        private sealed class BarState
        {
            public readonly List<string> Titles = [];
            public readonly List<(int On, bool Enabled)[]> Leading = [], Trailing = [];
        }

        private BarButton[] Buttons(Line l, int id, string side, List<(int On, bool Enabled)[]> states)
        {
            var buttons = new BarButton[l.Int()];
            for (int i = 0; i < buttons.Length; i++)
            {
                string icon = l.Text(), off = l.Text(), tip = l.Text();
                int at = i;
                (int On, bool Enabled)[] state = [(l.Int(), l.Bool())];
                states.Add(state);
                buttons[i] = new BarButton(icon, () => _events.Add($"bar {side} {id} {at}"), tip.Length > 0 ? tip : null)
                {
                    IconOff = off.Length > 0 ? off : null,
                    IsOn = state[0].On < 0 ? null : () => state[0].On > 0,
                    IsEnabled = () => state[0].Enabled,
                };
            }
            return buttons;
        }

        /// <summary>A menu whose title changes is the one Alt and a letter do not open: it has
        /// its title from a function.</summary>
        private Menu[] Menus(Line l, BarState state)
        {
            var menus = new Menu[l.Int()];
            state.Titles.Clear();
            for (int i = 0; i < menus.Length; i++)
            {
                string title = l.Text();
                bool tag = l.Bool(), letter = l.Bool();
                string items = l.Text();
                int at = i;
                state.Titles.Add(title);
                menus[i] = new Menu(title)
                {
                    Tag = tag,
                    TitleSource = letter ? null : () => state.Titles[at],
                    ItemsSource = () => Items(items),
                };
            }
            return menus;
        }

        private void Split(Line l)
        {
            int id = l.Int(), parent = l.Int();
            int width = l.Int(), height = l.Int(), grow = l.Int();
            bool stacked = l.Bool();
            float ratio = l.Int() / 100f;
            int minFirst = l.Int(), minSecond = l.Int();
            bool focusable = l.Bool();
            Widget Pane()
            {
                int pane = l.Int();
                var box = new Container();
                box.Node.Direction = l.Bool() ? FlexDirection.Column : FlexDirection.Row;
                _texts[pane] = "";
                _widgets[pane] = box;
                return box;
            }
            var first = Pane();
            var second = Pane();
            var split = new Split(first, second, ratio, stacked)
            {
                MinFirst = minFirst,
                MinSecond = minSecond,
                Focusable = focusable,
            };
            Size(split, width, height, grow, 1);
            _texts[id] = "";
            _widgets[id] = split;
            _widgets[parent].AddChild(split);
        }

        private void AddPanel(Line l)
        {
            int id = l.Int(), parent = l.Int();
            int width = l.Int(), height = l.Int(), grow = l.Int(), min = l.Int();
            var frame = l.Bool() ? PanelFrame.Header : PanelFrame.Box;
            var direction = (CollapseDirection)l.Int();
            bool collapsible = l.Bool(), chip = l.Bool(), highlight = l.Bool();
            string lead = l.Text();
            _texts[id] = l.Text();
            var panel = new Panel(() => _texts[id])
            {
                Frame = frame,
                CollapseDirection = direction,
                Collapsible = collapsible,
                ChipWhenOpen = chip,
                HighlightFocus = highlight,
            };
            panel.Node.Direction = FlexDirection.Column;
            if (lead.Length > 0) panel.LeadChip = () => lead;
            panel.LeadChipClicked += () => Say($"lead {id}");
            panel.CollapseChanged += folded =>
            {
                if (!_quiet) Say($"folded {id} {(folded ? 1 : 0)}");
            };
            Size(panel, width, height, grow, 0);
            if (min >= 0)
            {
                if (direction >= CollapseDirection.Up) panel.Node.MinHeight = min;
                else panel.Node.MinWidth = min;
            }
            _widgets[id] = panel;
            _widgets[parent].AddChild(panel);
        }

        private void AddDivider(Line l)
        {
            int id = l.Int(), parent = l.Int();
            bool stacked = l.Bool(), after = l.Bool();
            int size = l.Int(), min = l.Int(), max = l.Int();
            bool focusable = l.Bool();
            int back = l.Int();
            var pane = new Container();
            pane.Node.Direction = l.Bool() ? FlexDirection.Column : FlexDirection.Row;
            _texts[id] = "";
            _texts[id + 1] = "";
            var divider = new Divider(pane, size, after, stacked) { Focusable = focusable };
            if (min >= 0) divider.Min = min;
            if (max >= 0) divider.Max = max;
            if (back >= 0) divider.Background = (ThemeRole)back;
            _widgets[id] = divider;
            _widgets[id + 1] = pane;
            if (after) { _widgets[parent].AddChild(divider); _widgets[parent].AddChild(pane); }
            else { _widgets[parent].AddChild(pane); _widgets[parent].AddChild(divider); }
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
            string[] words = l.Text().Split('|', StringSplitOptions.RemoveEmptyEntries);
            string mark = l.Text();
            if (words.Length > 0)
                field.Suggest = text => [.. words.Where(w => w.StartsWith(text, StringComparison.Ordinal))];
            if (mark.Length > 0) field.SuggestionText = w => mark + w;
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

        /// <summary>Whether anything animates as the port has it: the original also runs out,
        /// with nothing left to draw, the entrance of an overlay closed while opening, the fold
        /// of one a resize dropped, the flash of a widget a click destroyed, and the size glide of
        /// a picker that has closed.</summary>
        [DynamicDependency(DynamicallyAccessedMemberTypes.All, "QxTui.Animation.AnimationScheduler", "QxTui")]
        [DynamicDependency(DynamicallyAccessedMemberTypes.All, "QxTui.Animation.AnimationScheduler.Running", "QxTui")]
        [DynamicDependency(DynamicallyAccessedMemberTypes.NonPublicFields, typeof(App))]
        [DynamicDependency(DynamicallyAccessedMemberTypes.NonPublicFields, typeof(Picker))]
        [DynamicDependency(DynamicallyAccessedMemberTypes.NonPublicFields, typeof(Eased))]
        private bool Animating()
        {
            const BindingFlags any = BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic;
            var ghosts = (ICollection)typeof(App).GetField("_ghosts", any)!.GetValue(App)!;
            // entrances and folds are counted by what they still draw
            if (Entering(App).Count > 0 || ghosts.Count > 0) return true;
            var running = typeof(AnimationScheduler).GetField("_running", any)!.GetValue(App.Scheduler)!;
            foreach (var run in (IEnumerable)running)
            {
                var type = run.GetType();
                T Read<T>(string name) => type.GetProperty(name, any) is { } property
                    ? (T)property.GetValue(run)!
                    : (T)type.GetField(name, any)!.GetValue(run)!;
                if (Read<bool>("Discrete") || Read<bool>("Cancelled") || Left(run)) continue;
                var target = Read<Action<float>>("Write").Target;
                var lasts = Read<TimeSpan>("Duration");
                var easing = Read<Easing>("Easing");
                // the app's own tweens, not a widget's
                if (target is not Widget && (lasts == App.OverlayEntrance && easing == Easing.OutCubic
                    || lasts == App.OverlayExit && easing == Easing.InQuad)) continue;
                if (target is Widget widget && lasts == TimeSpan.FromMilliseconds(120)
                    && (_gone.Contains(run) || Destroyed(widget))) continue;
                if (target is Widget popup && PutAway(popup))
                {
                    _gone.Add(run);
                    continue;
                }
                return true;
            }
            return false;
        }

        /// <summary>Whether <paramref name="run"/> is the size glide of a picker no longer
        /// open.</summary>
        private bool Left(object run)
        {
            const BindingFlags own = BindingFlags.Instance | BindingFlags.NonPublic;
            foreach (var picker in _widgets.Values.OfType<Picker>())
            {
                if (Overlays(App).Contains(picker) || _hidden.Contains(picker)) continue;
                foreach (var name in (string[])["_easedW", "_easedH"])
                {
                    var eased = typeof(Picker).GetField(name, own)!.GetValue(picker)!;
                    if (ReferenceEquals(typeof(Eased).GetField("_run", own)!.GetValue(eased), run))
                        return true;
                }
            }
            return false;
        }

        /// <summary>What ran on a suggestion list when it was last put away.</summary>
        private readonly HashSet<object> _gone = [];

        /// <summary>Runs <paramref name="act"/> once this frame has routed its input and before it
        /// is painted: the original's timers are read there.</summary>
        private void AfterInput(Action act)
        {
            IAnimationHandle? run = null;
            run = App.Scheduler.Animate(0, 1, new Transition(TimeSpan.Zero), _ =>
            {
                act();
                run!.Dispose();
            });
        }

        private Toast? Up => Overlays(App).OfType<Toast>().LastOrDefault();

        /// <summary>When the toast that is up goes, and where the pointer was as one came.</summary>
        private TimeSpan _toastEnds;
        private Toast? _settled;
        private (Widget? On, object? Item, bool Told)? _hover;

        /// <summary>A toast of the port's comes and goes without a word to anything else: the
        /// hover stays, and nobody is given the keyboard (parity/DIVERGENCES.md). The original
        /// forgets the hover at each: it is put aside here meanwhile.</summary>
        private void BeforeToast()
        {
            _hover ??= (Hovered(App), HoverItem(App), TipShown(App));
            Hovered(App) = null;
        }

        private void AfterToast() => AfterToast(2500);

        private void AfterToast(int lasts)
        {
            if (_hover is { } was)
            {
                _hover = null;
                (Hovered(App), HoverItem(App), TipShown(App)) = was;
            }
            if (Up is not { } toast || toast == _settled) return;
            _settled = toast;
            FocusBefore(App).Remove(toast);
            _toastEnds = _desk.Clock.Now + TimeSpan.FromMilliseconds(lasts);
        }

        // before the toast's own timer does, which would forget the hover
        private void EndToast()
        {
            if (Up is not { } toast || _desk.Clock.Now < _toastEnds) return;
            BeforeToast();
            App.PopOverlay(toast);
            AfterToast();
        }

        /// <summary>The fields about to paint are scrolled as the port's
        /// (parity/DIVERGENCES.md). A prompt places its own as it paints.</summary>
        private void HoldFields()
        {
            var screen = new Rect(0, 0, App.Back.Width, App.Back.Height);
            foreach (var field in Mounted(App).OfType<TextField>())
                if (field.Dirty || field.Parent is Prompt { Dirty: true })
                    LineEdits.HoldScroll(field, field.Parent is Prompt prompt ? BoxOf(prompt, screen).W - 4 : field.Rect.W);
        }

        /// <summary>As the port has it: tooltips and toasts stay in front of what opens or is
        /// raised later (parity/DIVERGENCES.md).</summary>
        private void HintsInFront()
        {
            MenusGoAlong();
            ListsOverFields();
            var stack = Overlays(App).ToList();
            var hints = stack.Where(Hint).ToList();
            var rest = stack.Except(hints).ToList();
            // what is dragged lies over the hints that were there before it, and under all of
            // them while something else lies over it
            int ghost = stack.FindIndex(Dragged);
            _overGhost.RemoveWhere(hint => ghost < 0 || stack.IndexOf(hint) < ghost);
            if (ghost >= 0) _overGhost.UnionWith(hints.Where(h => !_hints.Contains(h) && stack.IndexOf(h) > ghost));
            _hints = [.. hints];
            int under = rest.Count - (rest.Count > 0 && Dragged(rest[^1]) ? 1 : 0);
            List<Widget> want = [.. rest.Take(under), .. hints.Where(h => !_overGhost.Contains(h)),
                .. rest.Skip(under), .. hints.Where(_overGhost.Contains)];
            int same = want.Zip(stack).TakeWhile(pair => pair.First == pair.Second).Count();
            foreach (var widget in want.Skip(same)) App.BringToFront(widget);
            // where it stands depends on the boxes of the others, which it isn't told of
            Up?.Invalidate();
        }

        private static bool Hint(Widget w) => w is TooltipBox or Toast;
        private static bool Dragged(Widget w) => w.GetType().Name == "DragGhost";

        /// <summary>The hints of the last look, and those that came after what is dragged.</summary>
        private HashSet<Widget> _hints = [];
        private readonly HashSet<Widget> _overGhost = [];

        // a drag raises the window it enters, unless that is in front; a hint over it, which the
        // original's never were, makes it no less so. (A picker asked before its first frame
        // would take the size it has on no screen, and grow from there)
        private bool InFront(int x, int y) =>
            Overlays(App).LastOrDefault(w => !Hint(w) && !Dragged(w)) is { } top
            && _seen.Contains(top) && top.HitTest(x, y);

        /// <summary>The port's window takes the lists and menus opened from it along when it is
        /// raised (parity/DIVERGENCES.md). The original leaves them under it.</summary>
        private void ListsAlong()
        {
            AfterToast();
            var stack = Overlays(App);
            foreach (var menu in stack.OfType<ContextMenuPopup>())
                _openedFrom.TryAdd(menu, ParentMenu(menu) ?? (_inputOn is ContextMenuPopup ? null : _inputOn));
            _inputOn = null;
            foreach (var list in stack.ToList())
            {
                var around = list is ContextMenuPopup menu ? _openedFrom[menu]
                    : list.GetType().Name == "SuggestionPopup" ? FieldOf(list) : null;
                while (around is not null && !stack.Contains(around)) around = around.Parent;
                if (around is not null && stack.IndexOf(list) < stack.IndexOf(around)) App.BringToFront(list);
            }
        }

        private HashSet<Widget> _listsUp = [];

        // the port's list comes just over its field, under what was opened over that since
        // (parity/DIVERGENCES.md); the original's, once made, lies where it was made
        private void ListsOverFields()
        {
            var up = Overlays(App).Where(w => w.GetType().Name == "SuggestionPopup" && !PutAway(w)).ToHashSet();
            foreach (var list in up.Where(list => !_listsUp.Contains(list)))
            {
                var stack = Overlays(App).ToList();
                Widget? around = FieldOf(list);
                while (around is not null && !stack.Contains(around)) around = around.Parent;
                int at = around is null ? 0 : stack.IndexOf(around) + 1;
                if (stack.IndexOf(list) == at) continue;
                foreach (var over in stack.Skip(at).Where(w => w != list)) App.BringToFront(over);
            }
            _listsUp = up;
        }

        [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_parent")]
        private static extern ref ContextMenuPopup? ParentMenu(ContextMenuPopup menu);

        [DynamicDependency(DynamicallyAccessedMemberTypes.NonPublicFields, "QxTui.Widgets.SuggestionPopup", "QxTui")]
        private static TextField FieldOf(Widget list) => (TextField)list.GetType()
            .GetField("_field", BindingFlags.Instance | BindingFlags.NonPublic)!.GetValue(list)!;

        // the port's suggestion list closes when it has nothing to show, and its flash with it
        private static bool PutAway(Widget widget)
        {
            return widget.GetType().Name == "SuggestionPopup" && !FieldOf(widget).SuggestionsVisible;
        }

        private bool Destroyed(Widget widget)
        {
            if (_removed.Contains(widget)) return true;
            while (widget.Parent is { } parent) widget = parent;
            return widget is Modal or ContextMenuPopup or Prompt or Picker or Finder or SettingsView
                && !Overlays(App).Contains(widget) && !_hidden.Contains(widget);
        }

        public void Frame(Reply r)
        {
            HeedSize();
            if (Up is not null) AfterInput(EndToast);
            if (App.Drag is { } drag) App.DragRaisesWindows = !InFront(drag.X, drag.Y);
            App.RunFrame();
            _seen.Clear();
            _seen.UnionWith(Overlays(App));
            SayOwed();
            foreach (var said in _events) Say(said);
            _events.Clear();
            // the drag's timer runs all along here, in the port only at an edge
            // a resize settling is a frame due too, which the original keeps apart from its timers
            var due = new[] { App.Scheduler.NextDiscreteDeadline(), ResizeSettleAt(App) }.Min();
            var next = App.Drag is not null ? "drag"
                : due is { } at ? $"{(long)at.TotalMilliseconds}" : "-";
            Say($"next {next} animating {(Animating() ? 1 : 0)}");
            r.Add(_log.ToString());
            r.Add(LinedBlanks.Shown(_desk.Terminal.Written));
            LinedBlanks.Unmark(App.Back);
            r.Add(Buffers.Dump(App.Back));
            _log.Clear();
            _desk.Terminal.Written.ResetWrittenCount();
        }

        public void Dispose()
        {
            // nothing left waiting for a script that is over
            _work.Set();
            SpinWait.SpinUntil(Idle);
            _desk.Dispose();
        }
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
                    default: world!.Run(l); world.SayOwed(); world.ForgetClosed(); break;
                }
            }
        }
        finally
        {
            world?.Dispose();
        }
    }
}
