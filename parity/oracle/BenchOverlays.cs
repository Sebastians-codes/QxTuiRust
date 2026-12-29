using QxTui.Core;
using QxTui.Widgets;

namespace Oracle;

/// <summary>Frames with an overlay over the wide tree of <see cref="BenchWidgets"/>. The same in
/// crates/parity/src/bench/overlays.rs.</summary>
internal static class BenchOverlays
{
    private static readonly string[] Words = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"];

    public static Dictionary<string, Func<Step>> Scenes()
    {
        var scenes = new Dictionary<string, Func<Step>>();
        foreach (var (width, height, suffix) in new[] { (200, 60, ""), (600, 180, "-600x180"), (1920, 540, "-1920x540") })
        {
            void Add(string what, Func<BenchWidgets.State, Action<int>> open) =>
                scenes[$"overlay-{what}{suffix}"] = () => Of(width, height, open);

            Add("still", s =>
            {
                s.App.PushOverlay(Box(dim: true));
                return _ => { };
            });
            // a floating window over a screen that changes
            Add("over", s =>
            {
                s.App.PushOverlay(Box(dim: false));
                return frame => s.Texts[s.One] = Words[frame % Words.Length];
            });
            // a modal hides what changes
            Add("under", s =>
            {
                s.App.PushOverlay(Box(dim: true));
                return frame => s.Texts[s.One] = Words[frame % Words.Length];
            });
            // the same with every label changing: the whole page to dim again
            Add("flood", s =>
            {
                s.App.PushOverlay(Box(dim: true));
                return frame =>
                {
                    for (int i = 0; i < s.Texts.Length; i++) s.Texts[i] = Words[(i + frame) % Words.Length];
                };
            });
            Add("move", s =>
            {
                var box = Box(dim: false);
                s.App.PushOverlay(box);
                return frame => box.OffsetX = frame % 40 - 20;
            });
            Add("open", s =>
            {
                Modal? box = null;
                s.App.OverlayShadows = true;
                return _ =>
                {
                    if (box is null) s.App.PushOverlay(box = Box(dim: false));
                    else
                    {
                        s.App.PopOverlay(box);
                        box = null;
                    }
                };
            });
            Add("menu", s =>
            {
                var items = Enumerable.Range(0, 30).Select(i => new MenuItem($"item {i}", Msg: i, Hint: "ctrl+x")).ToArray();
                s.App.PushOverlay(new ContextMenuPopup(items, 10, 5));
                return _ =>
                {
                    foreach (byte b in "\x1b[B"u8) s.Term.Input.Enqueue(b);
                };
            });
            // a toast at rest over a screen that changes, and each frame one in place of the last
            Add("toast-over", s =>
            {
                s.App.Toast(Note);
                return frame => s.Texts[s.One] = Words[frame % Words.Length];
            });
            Add("toast-new", s => frame => s.App.Toast(frame % 2 == 0 ? Note : "saved", (ToastKind)(frame % 4)));
            // a list of 100,000 lines: at rest, and searched again for each letter
            Add("pick-still", s =>
            {
                s.App.PushOverlay(LongList());
                return _ => { };
            });
            Add("pick-type", s =>
            {
                s.App.PushOverlay(LongList());
                return frame => Type(s, frame);
            });
            Add("finder-still", s =>
            {
                s.App.PushOverlay(LongFinder());
                return _ => { };
            });
            Add("finder-type", s =>
            {
                s.App.PushOverlay(LongFinder());
                return frame => Type(s, frame);
            });
            Add("prompt-type", s =>
            {
                s.App.PushOverlay(new Prompt("commit message", "message", _ => { }));
                return frame => Type(s, frame);
            });
            // a settings page: gone down and back up, and searched
            Add("settings-move", s =>
            {
                s.App.PushOverlay(Settings());
                return frame =>
                {
                    foreach (byte b in frame % 80 < 40 ? "\x1b[B"u8 : "\x1b[A"u8) s.Term.Input.Enqueue(b);
                };
            });
            Add("settings-type", s =>
            {
                s.App.PushOverlay(Settings());
                return frame => Type(s, frame);
            });
        }
        return scenes;
    }

    private const string Note = "merge failed: CONFLICT in src/app.cs and two other files, see the log for the rest";

    private static Picker LongList()
    {
        string[] items = [.. Enumerable.Range(0, 100_000).Select(i => $"item {i}")];
        return new Picker("pick", () => items, (_, _) => { },
            search: query => [.. items.Where(item => item.Contains(query, StringComparison.Ordinal))]);
    }

    /// <summary>Ranked on the frame thread, so that each frame does its own ranking and both sides draw
    /// the same.</summary>
    private static Finder LongFinder()
    {
        var finder = new Finder("Files") { RankInPlaceLimit = int.MaxValue };
        finder.SetItems([.. Enumerable.Range(0, 100_000).Select(i => new FinderItem($"item {i}"))]);
        return finder;
    }

    /// <summary>A hundred settings in four sections, a kind after another.</summary>
    private static SettingsView Settings()
    {
        string[] options = ["Top", "Bottom", "Off"];
        var sections = Enumerable.Range(0, 4).Select(section => new SettingsSection($"Section {section}",
            [.. Enumerable.Range(section * 25, 25).Select(Setting)]));
        return new SettingsView("Settings", [.. sections]);

        Setting Setting(int i)
        {
            string title = $"Setting {i}";
            string description = $"What setting {i} does, said at some length so that a narrow box has to wrap it.";
            return (i % 4) switch
            {
                0 => new ToggleSetting(title, () => i % 8 == 0, _ => { }, description),
                1 => new ChoiceSetting(title, options, () => i % 3, _ => { }, description),
                2 => new NumberSetting(title, 0, 1000, () => i, _ => { }, description) { Unit = "ms" },
                _ => new ActionSetting(title, "Edit…", () => { }, description),
            };
        }
    }

    /// <summary>A letter typed, and in the next frame taken back.</summary>
    private static void Type(BenchWidgets.State s, int frame)
    {
        foreach (byte b in frame % 2 == 0 ? "7"u8 : "\x7f"u8) s.Term.Input.Enqueue(b);
    }

    private static Modal Box(bool dim)
    {
        string[] lines = ["Delete the three files you selected?", "They go to the trash and can be taken back."];
        return new Modal("confirm", () => lines, dim: dim, chips: [new ChipAction("delete"), new ChipAction("cancel")]);
    }

    private static Step Of(int width, int height, Func<BenchWidgets.State, Action<int>> open)
    {
        var s = BenchWidgets.Build(false, width, height);
        var change = open(s);
        s.App.RunFrame();
        return frame =>
        {
            s.Term.Written.ResetWrittenCount();
            change(frame);
            s.App.RunFrame();
            return s.Term.Written.WrittenSpan;
        };
    }
}
