using System.Buffers;
using QxTui.Animation;
using QxTui.Core;
using QxTui.Layout;
using QxTui.Terminal;

namespace Oracle;

/// <summary>A terminal a script plays: it hands in the bytes it is given, keeps what is
/// written, and changes size when told.</summary>
internal sealed class ScriptTerminal(int width, int height) : ITerminal
{
    private readonly Queue<byte> _input = new();
    private bool _resized;

    public readonly ArrayBufferWriter<byte> Written = new();
    /// <summary>Told when the app takes or leaves the terminal.</summary>
    public Action<string>? Said;

    public int Width { get; private set; } = width;
    public int Height { get; private set; } = height;

    public void Input(ReadOnlySpan<byte> bytes)
    {
        foreach (byte b in bytes) _input.Enqueue(b);
    }

    public void Resize(int width, int height)
    {
        (Width, Height) = (width, height);
        _resized = true;
    }

    public bool ConsumeResize()
    {
        bool resized = _resized;
        _resized = false;
        return resized;
    }

    /// <summary>Called when the app's buffer is finished, right before it is drawn.</summary>
    public Action? Finished;

    // the one question an app asks between the two
    public bool Settling
    {
        get
        {
            Finished?.Invoke();
            return false;
        }
    }

    public bool TryReadInput(out byte b) => _input.TryDequeue(out b);
    public void Write(ReadOnlySpan<byte> bytes) => Written.Write(bytes);
    public void Enter() => Said?.Invoke("enter");
    public void Exit() => Said?.Invoke("exit");
    public void Exit(bool keepScreen) => Said?.Invoke(keepScreen ? "exit keep" : "exit");
    public void Suspend() => Said?.Invoke("suspend");
    public void Resume() => Said?.Invoke("resume");
    public void Dispose() { }
}

/// <summary>An app as a script drives it, the same on every run: time passes only when told,
/// frames are written on this thread as they are made, and the clipboard is its own.</summary>
internal sealed class Desk : IDisposable
{
    public readonly ScriptTerminal Terminal;
    public readonly VirtualTimeSource Clock = new();
    public readonly App App;
    public readonly List<string> Copied = [];
    public string Clipboard = "";

    public Desk(int width, int height, LayoutNode root)
    {
        Terminal = new(width, height);
        App = new App(Terminal, root, targetFps: 60, time: Clock, asyncPresenting: false)
        {
            ClipboardWriter = Copied.Add,
            ClipboardReader = () => Clipboard,
        };
        Terminal.Finished = () => LinedBlanks.Mark(App.Back);
    }

    public void Dispose() => App.Dispose();
}
