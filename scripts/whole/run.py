#!/usr/bin/env python3
"""The whole-package timing: the same program twice (C# and Rust), inside hyq, in a headless KWin of
its own, timed from the input to what the compositor shows. See PLAN.md beside this file.

    scripts/whole.sh
    timing.sh scripts/whole/run.py --installed HYQ --main HYQ --out DIR

--installed is a copy of the hyq in use, --main a build of hyq's local main. Both run with folders of
their own under --out and never see the running hyq."""
import argparse, json, os, random, statistics, subprocess, sys, threading, time

here = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, here)
import dbus
from PIL import Image, ImageChops
from fake import Fake
from own import Own, kind, wait_for

root = os.path.dirname(os.path.dirname(here))
PROGRAMS = {"cs": f"{root}/parity/.out-whole/whole", "rust": f"{root}/target/release/examples/whole"}
COLUMNS = {"A": ("installed", "cs"), "B": ("main", "rust"), "C": ("installed", "rust")}
SCENES = ["keys", "scroll", "burst", "hover", "popup", "picture", "still", "log"]
KEY = {"esc": 1, "o": 24, "j": 36, "k": 37, "b": 48}
FONT, FONT_SIZE = "DejaVu Sans Mono", 9
ENDS = [(40, 120, 230), (40, 200, 80)]
ECHO = [(230, 230, 230), (230, 120, 40)]


class Screen:
    """What the run's compositor shows, a region at a time."""

    def __init__(self, own):
        bus = dbus.bus.BusConnection(open(own.run + "/bus").read().strip())
        if not wait_for(lambda: bus.name_has_owner("org.kde.KWin"), 10):
            raise RuntimeError("KWin never appeared on the run's bus")
        self.it = dbus.Interface(bus.get_object("org.kde.KWin", "/org/kde/KWin/ScreenShot2"),
                                 "org.kde.KWin.ScreenShot2")

    def grab(self, x, y, w, h):
        r, wr = os.pipe()
        data = []
        reader = threading.Thread(target=lambda: data.append(os.fdopen(r, "rb").read()))
        reader.start()
        got = self.it.CaptureArea(x, y, dbus.types.UInt32(w), dbus.types.UInt32(h), {}, dbus.types.UnixFd(wr))
        os.close(wr)
        reader.join()
        # QImage's formats: 4 to 6 are blue first, 16 to 18 red first
        mode = "BGRA" if int(got["format"]) <= 6 else "RGBA"
        return Image.frombuffer("RGBA", (int(got["width"]), int(got["height"])), data[0], "raw", mode,
                                int(got["stride"]), 1).convert("RGB")


class Run:
    def __init__(self, a, column, card, hz, cols, rows, cell, scene, tag):
        hyq, program = COLUMNS[column]
        self.hz, self.cols, self.rows, (self.cw, self.ch) = hz, cols, rows, cell
        self.scene, self.samples = scene, a.samples
        size = (round(cols * self.cw), round(rows * self.ch)) if cols else (1920, 1080)
        run = f"{a.out}/r/{tag}"
        # the program waits for a line, so that its start is timed from a moment known here
        # log is a plain program's output through hyq, the same program in every column
        started = f"python3 {here}/log.py" if scene == "log" else f"{PROGRAMS[program]} {scene} {hz}"
        command = f"mkfifo go; read x < go; exec {started} 2> err"
        self.own = Own(run, {"installed": a.installed, "main": a.main}[hyq], card, {"a": command},
                       port=7700 + random.randrange(200), size=size,
                       env={"KWIN_WAYLAND_NO_PERMISSION_CHECKS": "1"})
        os.makedirs(f"{run}/config/hyq")
        open(f"{run}/config/hyq/config", "w").write("\n".join([
            f"font = {FONT}", f"font-size = {FONT_SIZE}", "gaps = 0", "borders = off", "border-width = 0",
            "padding = 0", "margin = 0", "column-width = 100%", "bar = off", "session-tabs = off",
            "opacity = 100%", "blur = off"]) + "\n")
        open(f"{run}/config/kwinrulesrc", "w").write(
            "[General]\ncount=1\nrules=1\n\n[1]\nDescription=all\nfullscreen=true\nfullscreenrule=2\n"
            "noborder=true\nnoborderrule=2\nwmclass=.*\nwmclassmatch=3\n")
        self.size = size

    def __enter__(self):
        self.own.__enter__()
        way = f"{self.own.run}/rt/way"
        if self.hz != 60:
            w, h = self.size
            env = {**self.own.env, "WAYLAND_DISPLAY": way}
            for change in (f"output.1.addCustomMode.{w}.{h}.{self.hz}000.full", f"output.1.mode.{w}x{h}@{self.hz}"):
                subprocess.run(["timeout", "8", "kscreen-doctor", change], env=env, capture_output=True)
        self.screen, self.fake = Screen(self.own), Fake(way)
        go = f"{self.own.run}/panes/a/go"
        if not wait_for(lambda: os.path.exists(go), 10):
            raise RuntimeError("the pane never waited")
        time.sleep(2)
        self.start = time.monotonic()
        open(go, "w").write("\n")
        return self

    def __exit__(self, *_):
        self.own.__exit__()

    def shared(self):
        """Whether the program draws into a screen it shares with hyq, as Zemes does."""
        for p, cmd in self.own.mine().items():
            if kind(cmd) == "program":
                return "memfd:hyq" in open(f"/proc/{p}/maps").read()
        raise RuntimeError("the program is gone")

    # where things are

    def point(self, col, row, w=1, h=1):
        """A few pixels in the middle of a cell, or of the first of several."""
        return (int((col + 0.5) * self.cw) - 1, int((row + 0.5) * self.ch) - 1, w, h)

    def cells(self, col, row, n):
        return (int(col * self.cw), int(row * self.ch), int(n * self.cw), int(self.ch))

    def shot(self, name=None):
        image = self.screen.grab(0, 0, *self.size)
        if name:
            image.save(f"{self.own.run}/{name}.png")
        return image

    def until(self, region, what, since, limit=5.0):
        """Milliseconds from `since` to the first picture of the region that answers `what`, or None."""
        while True:
            seen = self.screen.grab(*region)
            now = time.monotonic()
            if what(seen):
                return (now - since) * 1000
            if now - since > limit:
                return None

    def press(self, key):
        time.sleep(random.uniform(0.05, 0.12))  # no beat with the refreshes
        at = time.monotonic()
        self.fake.key(KEY[key])
        return at

    def changes(self, region, seconds):
        """How often the region changed a second, and the refreshes it stood still through."""
        last, times = None, []
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            seen = self.screen.grab(*region).tobytes()
            if seen != last:
                times.append(time.monotonic())
                last = seen
        period = 1 / self.hz
        gaps = [b - a for a, b in zip(times[1:], times[2:])]
        missed = sum(max(0, round(g / period) - 1) for g in gaps)
        return {"changes_s": len(gaps) / sum(gaps) if gaps else 0.0,
                "missed_pct": 100 * missed / (missed + len(gaps)) if gaps else 100.0}


def near(a, b, by=6):
    return all(abs(x - y) <= by for x, y in zip(a, b))


def colour(expected):
    return lambda seen: near(seen.getpixel((0, 0)), expected)


def echoes(run, out):
    echo = run.point(17, run.rows - 1)
    for k in range(1, run.samples + 1):
        at = run.press("k")
        out.append(run.until(echo, colour(ECHO[k % 2]), at))


def measure(run):
    got = {}
    rows, cols = run.rows, run.cols
    ms = []
    if run.scene == "keys":
        echoes(run, ms)
        got["mover"] = run.changes(run.cells(30, 0, cols - 31), 2)
    elif run.scene == "picture":
        echoes(run, ms)
        got["mover"] = run.changes(run.point(40, 6, 2, 2), 2)
    elif run.scene == "scroll":
        numbers = run.cells(0, 1, 6)
        for _ in range(run.samples):
            before = run.screen.grab(*numbers).tobytes()
            at = run.press("j")
            ms.append(run.until(numbers, lambda s: s.tobytes() != before, at))
    elif run.scene in ("burst", "log"):
        done = run.point(35, rows - 1)
        for k in range(1, max(10, run.samples // 2) + 1):
            at = run.press("b")
            ms.append(run.until(done, colour(ENDS[k % 2]), at, 60))
            time.sleep(0.5)
    elif run.scene == "hover":
        targets = [3 + i * (rows - 8) // 7 for i in range(8)]
        col = cols * 3 // 4
        base = {r: run.screen.grab(*run.point(col, r)).tobytes() for r in targets}
        for i in range(run.samples):
            row = targets[(i * 3) % 8]
            time.sleep(random.uniform(0.05, 0.12))
            at = time.monotonic()
            run.fake.move((col + 0.5) * run.cw, (row + 0.5) * run.ch)
            ms.append(run.until(run.point(col, row), lambda s: s.tobytes() != base[row], at, 1))
    elif run.scene == "popup":
        corner = run.point(cols // 2 - 30, rows // 2)
        for _ in range(max(5, run.samples // 2)):
            before = run.screen.grab(*corner).tobytes()
            at = run.press("o")
            ms.append(run.until(corner, lambda s: s.tobytes() != before, at))
            time.sleep(0.5)
            run.press("esc")
            time.sleep(0.5)
        got["drag"] = drag(run)
    if ms:
        got["ms"] = ms
    return got


def drag(run):
    """The pop-up is taken by its top row and carried to and fro; timed is its right edge."""
    run.press("o")
    time.sleep(0.8)
    run.shot("popup")
    # both libraries centre the same box, of 40 by 12 cells, for these lines
    left, top = (run.cols - 40) // 2, (run.rows - 12) // 2
    x, y = (left + 20.5) * run.cw, (top + 0.5) * run.ch
    probe = run.point(left + 42, run.rows // 2)
    outside = run.screen.grab(*probe).tobytes()
    run.fake.move(x, y)
    time.sleep(0.2)
    run.fake.button(1)
    time.sleep(0.2)
    ms = []
    for i in range(run.samples):
        there = i % 2 == 0
        time.sleep(random.uniform(0.05, 0.12))
        at = time.monotonic()
        run.fake.move(x + (4 * run.cw if there else 0), y)
        ms.append(run.until(probe, lambda s: (s.tobytes() != outside) == there, at, 1))
        if i == 0:
            run.shot("dragged")
    run.fake.button(0)
    return ms


def one(a, column, card, hz, cols, rows, cell, scene, tag):
    with Run(a, column, card, hz, cols, rows, cell, scene, tag) as run:
        magenta = (255, 0, 255)
        startup = run.until(run.point(0, 0), colour(magenta), run.start, 15)
        result = {"column": column, "card": card, "hz": hz, "size": f"{cols}x{rows}", "scene": scene,
                  "startup_ms": startup}
        if startup is None:
            run.shot("no-start")
            return result
        time.sleep(1.5)
        result["shared"] = run.shared()
        if result["shared"] != (column == "B" and scene != "log"):
            raise RuntimeError(f"column {column} {'shares' if result['shared'] else 'does not share'} a screen with hyq")
        result["asked"] = open(f"{run.own.run}/panes/a/size").read()
        run.shot("first")
        result["first"], result["row"] = f"{run.own.run}/first.png", run.ch
        before, began = run.own.cpu(), time.monotonic()
        if scene == "still":
            time.sleep(5)
        result.update(measure(run))
        lasted = time.monotonic() - began
        cpu = {}
        for thread, ran in run.own.cpu().items():
            cpu[thread[0]] = cpu.get(thread[0], 0) + ran - before.get(thread, 0)
        # a second of burst or log is mostly how long was waited, so there it is by the one
        if scene in ("burst", "log"):
            result["cpu"], result["per"] = {who: ran / len(result["ms"]) for who, ran in cpu.items()}, f"ms a {scene}"
        else:
            result["cpu"], result["per"] = {who: ran / lasted for who, ran in cpu.items()}, "ms a second"
        result["pss_mib"] = run.own.memory()
        run.shot("last")
        return result


def cell_of(a, card):
    """The font's cell in pixels, read off the magenta cell the program puts in the corner."""
    with Run(a, "A", card, 60, 0, 0, (10, 20), "still", f"probe-{card}") as run:
        time.sleep(4)
        image = run.shot("probe")
        mask = Image.new("L", image.size)
        mask.putdata([255 if p == (255, 0, 255) else 0 for p in image.get_flattened_data()])
        left, top, right, bottom = mask.getbbox()
        assert (left, top) == (0, 0), (left, top, right, bottom)
        return right, bottom


def middle(values, part=0.5):
    values = sorted(v for v in values if v is not None)
    return values[min(len(values) - 1, int(len(values) * part))] if values else None


def unlike(one, other, row):
    """The pixels of the body, between header and footer, that two first screens differ in, %."""
    a, b = (Image.open(path) for path in (one, other))
    body = (0, row, a.width, a.height - row)
    apart = ImageChops.difference(a.crop(body), b.crop(body)).convert("L").point(lambda d: 255 if d > 16 else 0)
    return 100 * apart.histogram()[255] / (apart.width * apart.height)


def starts(results):
    """The start is the same work in every scene, so all runs of a setting count as its samples."""
    groups = {}
    for r in results:
        if r["scene"] == "log":
            continue  # another program's start
        groups.setdefault((r["card"], r["hz"], r["size"]), {}).setdefault(r["column"], []).append(r["startup_ms"])
    for (card, hz, size), by in groups.items():
        print(f"\nstart to KWin  {size}  {hz} Hz  {card}")
        print(f"  {'':28}" + "".join(f"{c:>12}" for c in by))
        for name, part in (("ms, middle", 0.5), ("ms, largest", 1.0)):
            print(f"  {name:28}" + "".join(f"{middle(v, part) or 0:>12.1f}" for v in by.values()))
        print(f"  {'samples':28}" + "".join(f"{len(v):>12}" for v in by.values()))


def table(results):
    """One block per card, rate, size and scene: a line per measure, a column per column."""
    starts(results)
    groups = {}
    for r in results:
        groups.setdefault((r["card"], r["hz"], r["size"], r["scene"]), {}).setdefault(r["column"], []).append(r)
    for (card, hz, size, scene), by in groups.items():
        print(f"\n{scene}  {size}  {hz} Hz  {card}")
        lines = {}
        for column, runs in by.items():
            def put(name, value):
                lines.setdefault(name, {})[column] = value
            all_of = lambda key: [v for r in runs for v in r.get(key) or []]
            for key, name in (("ms", "to KWin"), ("drag", "drag to KWin")):
                values = all_of(key)
                if values:
                    put(f"{name} ms, middle", middle(values))
                    # of fewer than 20 the 95th is only the largest
                    put(f"{name} ms, 95 %", middle(values, 0.95) if len(values) >= 20 else None)
                    put(f"{name} ms, largest", max((v for v in values if v is not None), default=None))
                    put(f"{name}, samples", len(values))
                    # a whole run can come out slower than the next, whatever its column
                    each = [middle(r[key]) for r in runs if r.get(key)]
                    each = [v for v in each if v is not None]
                    put(f"{name}, lowest run's middle", min(each, default=None))
                    put(f"{name}, highest run's middle", max(each, default=None))
                    put(f"{name}, never seen", sum(v is None for v in values))
            movers = [r["mover"] for r in runs if "mover" in r]
            if movers:
                put("new pictures a second", statistics.median(m["changes_s"] for m in movers))
                put("periods with none, %", statistics.median(m["missed_pct"] for m in movers))
            for who in ("program", "hyq"):
                values = [r["cpu"].get(who, 0) for r in runs if "cpu" in r]
                if values:
                    put(f"CPU {who}, {runs[0]['per']}", statistics.median(values))
                    put(f"memory {who}, MiB", statistics.median(r["pss_mib"].get(who, 0) for r in runs if "pss_mib" in r))
            if scene != "picture" and "A" in by and column != "A" and runs[0].get("first"):
                put("pixels unlike A, %", unlike(by["A"][0]["first"], runs[0]["first"], runs[0]["row"]))
            put("size the program saw", " ".join(sorted({r.get("asked", "-").replace(" ", "x") for r in runs})))
        print(f"  {'':28}" + "".join(f"{c:>12}" for c in by))
        for name, values in lines.items():
            def show(v):
                return "-" if v is None else v if isinstance(v, str) else f"{v:.1f}" if isinstance(v, float) else str(v)
            print(f"  {name:28}" + "".join(f"{show(values.get(c)):>12}" for c in by))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--installed")
    p.add_argument("--main")
    p.add_argument("--out", required=True)
    p.add_argument("--table", action="store_true", help="only print what results.jsonl holds")
    p.add_argument("--sizes", default="200x60")
    p.add_argument("--hz", default="60")
    p.add_argument("--cards", default="nvidia")
    p.add_argument("--scenes", default=",".join(SCENES))
    p.add_argument("--columns", default="ABC")
    p.add_argument("--rounds", type=int, default=1)
    p.add_argument("--samples", type=int, default=20)
    a = p.parse_args()
    a.out = os.path.abspath(a.out)
    path = f"{a.out}/results.jsonl"
    if not a.table:
        os.makedirs(a.out, exist_ok=True)
        cells = {card: cell_of(a, card) for card in a.cards.split(",")}
        print("cells", cells, flush=True)
        with open(path, "a") as results:
            for round_ in range(a.rounds):
                order = a.columns if round_ % 2 == 0 else a.columns[::-1]
                for card in a.cards.split(","):
                    for hz in map(int, a.hz.split(",")):
                        for size in a.sizes.split(","):
                            cols, rows = map(int, size.split("x"))
                            for scene in a.scenes.split(","):
                                for column in order:
                                    # C runs in the same hyq as A, and this program is no QxTui's
                                    if scene == "log" and column == "C":
                                        continue
                                    tag = f"{card[0]}{hz}-{cols}-{scene}-{column}{round_}"
                                    try:
                                        got = one(a, column, card, hz, cols, rows, cells[card], scene, tag)
                                    except Exception as e:  # one run lost must not lose the rest
                                        print(f"{tag}: {e!r}", flush=True)
                                        continue
                                    results.write(json.dumps(got) + "\n")
                                    results.flush()
                                    print(tag, "ok" if got["startup_ms"] else "NO START", flush=True)
    table([json.loads(line) for line in open(path)])


if __name__ == "__main__":
    main()
